import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

export type Outcome = "published" | "already-published" | "transient" | "fatal";

export interface Package {
  dir: string;
  name: string;
  version: string;
}

export interface Registry {
  hasVersion(name: string, version: string): Promise<boolean>;
  hasTarball(name: string, version: string): Promise<boolean>;
}

export interface PublishDeps {
  registry: Registry;
  publish(dir: string): Promise<{ code: number; output: string }>;
  sleep(ms: number): Promise<void>;
  log(text: string): void;
  now(): number;
}

export const RETRY_DELAYS_MS = [10_000, 20_000, 40_000, 60_000, 60_000, 60_000, 60_000];
export const TARBALL_WAIT_MS = 15 * 60_000;
export const TARBALL_POLL_MS = 15_000;

const ALREADY = /cannot publish over (the )?previously (staged |published )?versions?/i;
const TRANSIENT = [
  /TLOG_CREATE_ENTRY_ERROR|CA_CREATE_SIGNING_CERTIFICATE_ERROR/,
  /^npm error .*\(5\d\d\)/m,
  /\bE5\d\d\b/,
  /\b5\d\d (Internal Server Error|Bad Gateway|Service Unavailable|Gateway Time-?out)\b/i,
  /\b(ECONNRESET|ETIMEDOUT|ECONNREFUSED|EAI_AGAIN|EPIPE|ENETUNREACH|ESOCKETTIMEDOUT|UND_ERR_[A-Z_]+)\b/,
  /socket hang up/i,
];

export function classify(code: number, output: string): Outcome {
  if (code === 0) return "published";
  if (ALREADY.test(output)) return "already-published";
  if (TRANSIENT.some((pattern) => pattern.test(output))) return "transient";
  return "fatal";
}

export async function publishWithRetry(pkg: Package, deps: PublishDeps): Promise<"published" | "already-published"> {
  const id = `${pkg.name}@${pkg.version}`;
  for (let attempt = 0; ; attempt++) {
    if (await deps.registry.hasVersion(pkg.name, pkg.version)) {
      deps.log(`${id} is already on the registry; skipping`);
      return "already-published";
    }
    const { code, output } = await deps.publish(pkg.dir);
    const outcome = classify(code, output);
    if (outcome === "published") return outcome;
    if (outcome === "already-published") {
      deps.log(`${id} was already published or staged by an earlier run (npm answered 409); treating it as published`);
      return outcome;
    }
    // fixme: placeholder copy
    if (outcome === "fatal") throw new Error(`npm publish ${id} failed with an error that is not transient (exit ${code}); not retrying`);
    const delay = RETRY_DELAYS_MS[attempt];
    // fixme: placeholder copy
    if (delay === undefined) throw new Error(`npm publish ${id} still failed with a transient error after ${attempt + 1} attempts`);
    deps.log(`${id}: transient publish failure (attempt ${attempt + 1} of ${RETRY_DELAYS_MS.length + 1}); retrying in ${delay / 1000}s`);
    await deps.sleep(delay);
  }
}

export async function waitForTarballs(packages: Package[], deps: PublishDeps) {
  const deadline = deps.now() + TARBALL_WAIT_MS;
  let pending = packages;
  while (true) {
    const ready = await Promise.all(pending.map((pkg) => deps.registry.hasTarball(pkg.name, pkg.version)));
    for (const [i, pkg] of pending.entries()) if (ready[i]) deps.log(`${pkg.name}@${pkg.version} tarball is downloadable`);
    pending = pending.filter((_, i) => !ready[i]);
    if (pending.length === 0) return;
    if (deps.now() >= deadline) {
      // fixme: placeholder copy
      throw new Error(`the registry still answers 404 for ${pending.map((p) => `${p.name}@${p.version}`).join(", ")} after ${TARBALL_WAIT_MS / 60_000} minutes; re-run the job to continue`);
    }
    deps.log(`waiting for ${pending.map((p) => p.name).join(", ")} to be downloadable`);
    await deps.sleep(TARBALL_POLL_MS);
  }
}

export async function publishAll(engines: Package[], root: Package, deps: PublishDeps) {
  for (const pkg of engines) await publishWithRetry(pkg, deps);
  await waitForTarballs(engines, deps);
  await publishWithRetry(root, deps);
  await waitForTarballs([root], deps);
  deps.log(`${root.name}@${root.version} and its ${engines.length} engine packages are on the registry`);
}

const tarballName = (name: string) => name.split("/").pop()!;

export function httpRegistry(base: string): Registry {
  const url = base.replace(/\/$/, "");
  const status = async (href: string, method: "GET" | "HEAD") => {
    try {
      return (await fetch(href, { method, headers: { "cache-control": "no-cache", pragma: "no-cache" } })).status;
    } catch {
      return 0;
    }
  };
  return {
    async hasVersion(name, version) {
      return (await status(`${url}/${name.replace("/", "%2f")}/${version}?cache=${Date.now()}`, "GET")) === 200;
    },
    async hasTarball(name, version) {
      return (await status(`${url}/${name}/-/${tarballName(name)}-${version}.tgz`, "HEAD")) === 200;
    },
  };
}

function npmPublish(dir: string): Promise<{ code: number; output: string }> {
  return new Promise((resolve) => {
    const child = spawn("npm", ["publish", dir, "--access", "public", "--provenance"], { stdio: ["ignore", "pipe", "pipe"] });
    let output = "";
    child.stdout.on("data", (chunk: Buffer) => {
      output += chunk;
      process.stdout.write(chunk);
    });
    child.stderr.on("data", (chunk: Buffer) => {
      output += chunk;
      process.stderr.write(chunk);
    });
    child.on("error", (error) => resolve({ code: 1, output: `${output}${error.message}` }));
    child.on("close", (code) => resolve({ code: code ?? 1, output }));
  });
}

function readPackage(dir: string): Package {
  const manifest = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8")) as { name: string; version: string };
  return { dir, name: manifest.name, version: manifest.version };
}

if (import.meta.main) {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      registry: { type: "string", default: "https://registry.npmjs.org" },
      "delay-scale": { type: "string", default: "1" },
    },
  });
  const scale = Number(values["delay-scale"]);
  const packages = positionals.map(readPackage);
  const root = packages.find((p) => p.name === "testingterm");
  const engines = packages.filter((p) => p !== root);
  const deps: PublishDeps = {
    registry: httpRegistry(values.registry!),
    publish: npmPublish,
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms * scale)),
    log: (text) => process.stderr.write(`npm-publish: ${text}\n`),
    now: () => Date.now() / scale,
  };
  try {
    // fixme: placeholder copy
    if (!root) throw new Error("no testingterm package among the directories given");
    await publishAll(engines, root, deps);
  } catch (error) {
    process.stderr.write(`npm-publish: ${(error as Error).message}\n`);
    process.exit(1);
  }
}
