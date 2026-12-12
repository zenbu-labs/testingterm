import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

import { realRetryDeps } from "./retry.ts";
import { dirStore, r2Store, type Store } from "./store.ts";

const ROOT = path.resolve(import.meta.dirname, "..");
const PACKAGE = path.join(ROOT, "packages", "testingterm");
const OUT = path.join(ROOT, "out");
const TARGETS = ["darwin-arm64", "darwin-x64", "linux-x64", "linux-arm64"] as const;
type Target = (typeof TARGETS)[number];
const ENGINES = ["testingterm-engine", "testingterm-engine-headed"];
const IMMUTABLE = "public, max-age=31536000, immutable";
const REVALIDATE = "no-cache";

export interface Bundle {
  file: string;
  sha256: string;
  size: number;
}

export interface Release {
  version: string;
  channel: string;
  node: string;
  publishedAt: string;
  targets: Partial<Record<Target, { app: Bundle; runtime: Bundle }>>;
}

const { values } = parseArgs({
  options: {
    to: { type: "string", default: path.join(OUT, "releases") },
    base: { type: "string" },
    engines: { type: "string" },
    channel: { type: "string" },
    node: { type: "string", default: "24.23.0" },
    targets: { type: "string" },
    build: { type: "boolean", default: true },
    force: { type: "boolean", default: false },
    "delay-scale": { type: "string", default: "1" },
  },
  allowNegative: true,
});

const log = (text: string) => process.stderr.write(`${text}\n`);
const run = (file: string, args: string[], cwd = ROOT, env: NodeJS.ProcessEnv = process.env) => execFileSync(file, args, { cwd, stdio: ["ignore", "inherit", "inherit"], env });
const sha256 = (body: Uint8Array) => createHash("sha256").update(body).digest("hex");
const json = (value: unknown) => new TextEncoder().encode(`${JSON.stringify(value, null, 2)}\n`);

function tar(dir: string, name: string, output: string) {
  const mac = process.platform === "darwin";
  const flags = mac ? ["--no-mac-metadata", "--no-xattrs", "--no-acls"] : ["--owner=0", "--group=0", "--numeric-owner"];
  fs.mkdirSync(path.dirname(output), { recursive: true });
  run("tar", [...flags, "-czf", output, "-C", dir, name], ROOT, { ...process.env, COPYFILE_DISABLE: "1" });
}

async function download(url: string, file: string) {
  if (fs.existsSync(file)) return;
  log(`downloading ${url}`);
  const response = await fetch(url);
  // fixme: placeholder copy
  if (!response.ok) throw new Error(`could not download ${url}: ${response.status}`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(`${file}.part`, new Uint8Array(await response.arrayBuffer()));
  fs.renameSync(`${file}.part`, file);
}

async function runtimeTarball(node: string, target: Target): Promise<string> {
  const name = `node-v${node}-${target}`;
  const cache = path.join(OUT, "cache");
  const archive = path.join(cache, `${name}.tar.gz`);
  const sums = path.join(cache, `SHASUMS256-${node}.txt`);
  await download(`https://nodejs.org/dist/v${node}/SHASUMS256.txt`, sums);
  await download(`https://nodejs.org/dist/v${node}/${name}.tar.gz`, archive);
  const expected = fs.readFileSync(sums, "utf8").split("\n").find((line) => line.endsWith(`  ${name}.tar.gz`))?.split(" ")[0];
  if (!expected || expected !== sha256(fs.readFileSync(archive))) {
    fs.rmSync(archive, { force: true });
    // fixme: placeholder copy
    throw new Error(`${name}.tar.gz does not match nodejs.org's checksum`);
  }
  const stage = path.join(OUT, "stage", "runtime");
  const top = `node-${node}-${target}`;
  fs.rmSync(path.join(stage, top), { recursive: true, force: true });
  fs.mkdirSync(stage, { recursive: true });
  run("tar", ["-xzf", archive, "-C", stage]);
  fs.renameSync(path.join(stage, name), path.join(stage, top));
  for (const extra of ["include", "share", "CHANGELOG.md", "README.md"]) fs.rmSync(path.join(stage, top, extra), { recursive: true, force: true });
  const output = path.join(OUT, "pack", `${top}.tar.gz`);
  tar(stage, top, output);
  return output;
}

function stageApp(version: string): string {
  const app = path.join(OUT, "stage", "app");
  fs.rmSync(app, { recursive: true, force: true });
  fs.mkdirSync(app, { recursive: true });
  const manifest = JSON.parse(fs.readFileSync(path.join(PACKAGE, "package.json"), "utf8")) as Record<string, unknown>;
  // fixme: placeholder copy
  if (manifest.version !== version) throw new Error(`packages/testingterm is ${manifest.version}, expected ${version}`);
  delete manifest.devDependencies;
  delete manifest.scripts;
  delete manifest.optionalDependencies;
  fs.writeFileSync(path.join(app, "package.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  fs.cpSync(path.join(PACKAGE, "dist"), path.join(app, "dist"), { recursive: true });
  fs.cpSync(path.join(PACKAGE, "skill"), path.join(app, "skill"), { recursive: true });
  fs.copyFileSync(path.join(ROOT, "LICENSE"), path.join(app, "LICENSE"));
  if (fs.existsSync(path.join(PACKAGE, "AGENT-DOCS.md"))) fs.copyFileSync(path.join(PACKAGE, "AGENT-DOCS.md"), path.join(app, "AGENT-DOCS.md"));
  run("npm", ["install", "--omit=dev", "--omit=optional", "--ignore-scripts", "--no-audit", "--no-fund", "--no-package-lock", "--loglevel=error"], app);
  return app;
}

function enginesFor(target: Target, dir: string | undefined): string | null {
  const candidates = dir ? [path.join(dir, target)] : process.platform + "-" + process.arch === target ? [path.join(ROOT, "engine", "target", "release")] : [];
  return candidates.find((d) => ENGINES.every((name) => fs.existsSync(path.join(d, name)))) ?? null;
}

function appTarball(app: string, version: string, target: Target, engines: string): string {
  const top = `testingterm-${version}-${target}`;
  const stage = path.join(OUT, "stage", "apps");
  const dir = path.join(stage, top);
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(stage, { recursive: true });
  fs.cpSync(app, dir, { recursive: true, verbatimSymlinks: true });
  fs.mkdirSync(path.join(dir, "engine"), { recursive: true });
  for (const name of ENGINES) {
    fs.copyFileSync(path.join(engines, name), path.join(dir, "engine", name));
    fs.chmodSync(path.join(dir, "engine", name), 0o755);
  }
  const output = path.join(OUT, "pack", `${top}.tar.gz`);
  tar(stage, top, output);
  return output;
}

function installer(release: Release, base: string): string {
  const template = fs.readFileSync(path.join(ROOT, "scripts", "install.sh"), "utf8");
  const rows = Object.entries(release.targets)
    .map(([target, t]) => `${target} ${t.app.file} ${t.app.sha256} ${t.app.size} ${t.runtime.file} ${t.runtime.sha256} ${t.runtime.size}`)
    .join("\n");
  return template
    .replaceAll("__VERSION__", release.version)
    .replaceAll("__CHANNEL__", release.channel)
    .replaceAll("__NODE__", release.node)
    .replaceAll("__BASE__", base)
    .replaceAll("__TARGETS__", rows);
}

async function upload(store: Store, key: string, file: string, contentType = "application/gzip"): Promise<Bundle> {
  const body = fs.readFileSync(file);
  await store.put(key, body, { contentType, cacheControl: IMMUTABLE });
  return { file: key, sha256: sha256(body), size: body.length };
}

async function fetchBundle(store: Store, bundle: Bundle) {
  const body = await store.get(bundle.file);
  // fixme: placeholder copy
  if (!body || sha256(body) !== bundle.sha256) throw new Error(`${bundle.file} is missing or does not match its recorded sha256`);
  fs.mkdirSync(path.join(OUT, "pack"), { recursive: true });
  fs.writeFileSync(path.join(OUT, "pack", path.basename(bundle.file)), body);
}

export async function release() {
  const manifest = JSON.parse(fs.readFileSync(path.join(PACKAGE, "package.json"), "utf8")) as { version: string };
  const version = manifest.version;
  const channel = values.channel ?? (version.includes("-") ? "alpha" : "stable");
  const store = values.to === "r2" ? r2Store(realRetryDeps("release", Number(values["delay-scale"]))) : dirStore(path.resolve(values.to!));
  const base = (values.base ?? (values.to === "r2" ? "https://testingterm.com/install" : "http://127.0.0.1:4790")).replace(/\/$/, "");
  const record = `v1/builds/${version}.json`;
  const done = !values.force && (await store.get(record));
  if (done) {
    log(`${version} is already on ${store.name}; downloading its app tarballs instead of uploading`);
    const published = JSON.parse(new TextDecoder().decode(done)) as Release;
    for (const { app } of Object.values(published.targets)) await fetchBundle(store, app);
    return published;
  }
  if (values.build) {
    if (!values.engines) run("cargo", ["build", "--release", "--manifest-path", path.join(ROOT, "engine", "Cargo.toml")]);
    run("pnpm", ["--filter", "testingterm", "build"]);
  }
  const wanted = (values.targets?.split(",") ?? TARGETS) as Target[];
  const targets = wanted.map((target) => ({ target, engines: enginesFor(target, values.engines) })).filter((t): t is { target: Target; engines: string } => t.engines !== null);
  // fixme: placeholder copy
  if (targets.length === 0) throw new Error("no engine binaries found; build them (pnpm engine) or pass --engines <dir> with <target>/testingterm-engine");
  const missing = wanted.filter((t) => !targets.some((x) => x.target === t));
  // fixme: placeholder copy
  if (missing.length && values.targets) throw new Error(`no engine binaries for ${missing.join(", ")}`);
  log(`release ${version} (${channel}) for ${targets.map((t) => t.target).join(", ")} → ${store.name}`);
  const app = stageApp(version);
  const node = values.node!;
  const result: Release = { version, channel, node, publishedAt: new Date().toISOString(), targets: {} };
  for (const { target, engines } of targets) {
    const appFile = appTarball(app, version, target, engines);
    const digest = sha256(fs.readFileSync(appFile)).slice(0, 12);
    const appBundle = await upload(store, `builds/${version}/${digest}/${path.basename(appFile)}`, appFile);
    const sidecar = `runtimes/${node}/node-${node}-${target}.json`;
    const existing = await store.get(sidecar);
    let runtime: Bundle;
    if (existing) {
      runtime = JSON.parse(new TextDecoder().decode(existing)) as Bundle;
    } else {
      const file = await runtimeTarball(node, target);
      runtime = await upload(store, `runtimes/${node}/${path.basename(file)}`, file);
      await store.put(sidecar, json(runtime), { contentType: "application/json", cacheControl: IMMUTABLE });
    }
    result.targets[target] = { app: appBundle, runtime };
    log(`  ${target}: app ${(appBundle.size / 1e6).toFixed(1)} MB, node ${(runtime.size / 1e6).toFixed(1)} MB`);
  }
  const script = new TextEncoder().encode(installer(result, base));
  for (const name of channel === "stable" ? ["stable", "alpha"] : [channel]) {
    const previous = await store.get(`v1/${name}/history.json`);
    const history = previous ? (JSON.parse(new TextDecoder().decode(previous)) as Release[]) : [];
    await store.put(`v1/${name}/history.json`, json([{ ...result, channel: name }, ...history.filter((r) => r.version !== version)]), { contentType: "application/json", cacheControl: REVALIDATE });
    await store.put(`v1/${name}/latest.json`, json({ ...result, channel: name }), { contentType: "application/json", cacheControl: REVALIDATE });
    await store.put(`v1/${name}/install.sh`, name === channel ? script : new TextEncoder().encode(installer({ ...result, channel: name }, base)), { contentType: "text/x-shellscript", cacheControl: REVALIDATE });
  }
  await store.put(record, json(result), { contentType: "application/json", cacheControl: IMMUTABLE });
  log(`published ${version}: ${base}/v1/${channel}/install.sh`);
  return result;
}

if (import.meta.main) {
  await release().catch((error: Error) => {
    process.stderr.write(`release: ${error.message}\n`);
    process.exit(1);
  });
}
