import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

import { isTransientText, realRetryDeps, retry, Transient, type RetryDeps } from "./retry.ts";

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

export interface PublishDeps extends RetryDeps {
  registry: Registry;
  publish(dir: string): Promise<{ code: number; output: string }>;
  now(): number;
}

export const TARBALL_WAIT_MS = 30 * 60_000;
export const TARBALL_POLL_MS = 15_000;

const ALREADY = /cannot publish over (the )?previously (staged |published )?versions?/i;

export function classify(code: number, output: string): Outcome {
  if (code === 0) return "published";
  if (ALREADY.test(output)) return "already-published";
  if (isTransientText(output)) return "transient";
  return "fatal";
}

export function publishWithRetry(pkg: Package, deps: PublishDeps): Promise<"published" | "already-published"> {
  const id = `${pkg.name}@${pkg.version}`;
  return retry(
    `npm publish ${id}`,
    async () => {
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
      // fixme: placeholder copy
      throw new Transient(`npm publish exited ${code}`);
    },
    deps,
  );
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
    ...realRetryDeps("npm-publish", scale),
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
