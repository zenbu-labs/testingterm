import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { promisify } from "node:util";

import { CHANNEL, RELEASES_URL, TARGET, installPaths, installed } from "../install.ts";
import { STATE_DIR, version } from "../paths.ts";
import type { Args } from "./args.ts";

const run = promisify(execFile);

interface Bundle {
  file: string;
  sha256: string;
  size: number;
}

interface Release {
  version: string;
  channel: string;
  node: string;
  publishedAt: string;
  targets: Record<string, { app: Bundle; runtime: Bundle }>;
}

function newer(a: string, b: string): boolean {
  const parse = (v: string) => v.split(/[.-]/).map((part) => (/^\d+$/.test(part) ? Number(part) : part));
  const [x, y] = [parse(a), parse(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const [p, q] = [x[i] ?? 0, y[i] ?? 0];
    if (p === q) continue;
    if (typeof p === "number" && typeof q === "number") return p > q;
    return String(p) > String(q);
  }
  return false;
}

async function get(url: string): Promise<Response> {
  try {
    return await fetch(url);
  } catch (error) {
    // fixme: placeholder copy
    throw new Error(`could not reach ${url}: ${(error as Error).cause instanceof Error ? ((error as Error).cause as Error).message : (error as Error).message}`);
  }
}

export async function latest(): Promise<Release | null> {
  const response = await get(`${RELEASES_URL}/v1/${CHANNEL}/latest.json`);
  if (response.status === 404) return null;
  // fixme: placeholder copy
  if (!response.ok) throw new Error(`could not check for updates: ${response.status} ${response.statusText}`);
  return (await response.json()) as Release;
}

async function download(bundle: Bundle, name: string): Promise<string> {
  const response = await get(`${RELEASES_URL}/${bundle.file}`);
  // fixme: placeholder copy
  if (!response.ok || !response.body) throw new Error(`download failed: ${response.status} ${response.statusText}`);
  fs.mkdirSync(installPaths.downloads, { recursive: true });
  const file = path.join(installPaths.downloads, name);
  const hash = createHash("sha256");
  const out = fs.createWriteStream(`${file}.part`);
  let received = 0;
  const tty = process.stderr.isTTY;
  for await (const chunk of response.body as unknown as AsyncIterable<Uint8Array>) {
    hash.update(chunk);
    received += chunk.length;
    if (!out.write(chunk)) await new Promise<void>((resolve) => out.once("drain", () => resolve()));
    if (tty) process.stderr.write(`\r${name}: ${Math.round((received / bundle.size) * 100)}%`);
  }
  await new Promise<void>((resolve, reject) => out.end((error?: Error | null) => (error ? reject(error) : resolve())));
  if (tty) process.stderr.write("\n");
  if (hash.digest("hex") !== bundle.sha256) {
    fs.rmSync(`${file}.part`, { force: true });
    // fixme: placeholder copy
    throw new Error("the download was corrupted (checksum mismatch); try again");
  }
  fs.renameSync(`${file}.part`, file);
  return file;
}

async function unpack(tarball: string, into: string) {
  const staging = `${into}.staging-${process.pid}`;
  fs.rmSync(staging, { recursive: true, force: true });
  fs.mkdirSync(staging, { recursive: true });
  await run("tar", ["-xzf", tarball, "-C", staging, "--strip-components", "1"]);
  fs.rmSync(into, { recursive: true, force: true });
  fs.renameSync(staging, into);
  fs.rmSync(tarball, { force: true });
}

function writeAtomic(file: string, text: string) {
  fs.writeFileSync(`${file}.${process.pid}.tmp`, text);
  fs.renameSync(`${file}.${process.pid}.tmp`, file);
}

function prune(keep: string[]) {
  for (const name of fs.readdirSync(installPaths.builds)) {
    if (!keep.includes(name) && !name.includes(".staging-")) fs.rmSync(path.join(installPaths.builds, name), { recursive: true, force: true });
  }
  const used = new Set(keep.map((v) => fs.readlinkSync(path.join(installPaths.builds, v, "runtime"), { encoding: "utf8" }).split("/").at(-1)));
  for (const name of fs.readdirSync(installPaths.runtimes)) {
    if (!used.has(name)) fs.rmSync(path.join(installPaths.runtimes, name), { recursive: true, force: true });
  }
}

export async function upgradeCommand(args: Args): Promise<number> {
  const check = args.flag("--check");
  args.positional();
  const current = version();
  const release = await latest();
  if (!release) {
    // fixme: placeholder copy
    process.stdout.write(`no ${CHANNEL} release is published yet\n`);
    return 0;
  }
  if (!newer(release.version, current)) {
    // fixme: placeholder copy
    process.stdout.write(`testingterm ${current} is up to date\n`);
    return 0;
  }
  if (check) {
    // fixme: placeholder copy
    process.stdout.write(`testingterm ${release.version} is available (you have ${current}); run testingterm upgrade\n`);
    return 0;
  }
  if (!installed()) {
    // fixme: placeholder copy
    process.stdout.write(`testingterm ${release.version} is available. This copy came from npm, so upgrade it with:\n  npm install -g testingterm@latest\n`);
    return 0;
  }
  const target = release.targets[TARGET];
  // fixme: placeholder copy
  if (!target) throw new Error(`${release.version} has no build for ${TARGET}`);
  const runtimeDir = path.join(installPaths.runtimes, release.node);
  if (!fs.existsSync(path.join(runtimeDir, "bin", "node"))) {
    // fixme: placeholder copy
    process.stdout.write(`downloading node ${release.node}\n`);
    await unpack(await download(target.runtime, `node-${release.node}-${TARGET}.tar.gz`), runtimeDir);
  }
  const buildDir = path.join(installPaths.builds, release.version);
  await unpack(await download(target.app, `testingterm-${release.version}-${TARGET}.tar.gz`), buildDir);
  fs.symlinkSync(path.join("..", "..", "runtimes", release.node), path.join(buildDir, "runtime"));
  await run(path.join(buildDir, "runtime", "bin", "node"), [path.join(buildDir, "dist", "cli", "main.js"), "version"]);
  const previous = fs.existsSync(installPaths.current) ? fs.readFileSync(installPaths.current, "utf8").trim() : null;
  if (previous && previous !== release.version) writeAtomic(installPaths.previous, previous);
  writeAtomic(installPaths.current, release.version);
  prune([release.version, ...(previous ? [previous] : [])].filter((v) => fs.existsSync(path.join(installPaths.builds, v))));
  if (fs.existsSync(path.join(STATE_DIR, "skill-choice")) && fs.readFileSync(path.join(STATE_DIR, "skill-choice"), "utf8").trim() === "yes") {
    await run(path.join(buildDir, "runtime", "bin", "node"), [path.join(buildDir, "dist", "cli", "main.js"), "setup", "--yes"]).catch(() => {});
  }
  // fixme: placeholder copy
  process.stdout.write(`upgraded testingterm ${current} → ${release.version}\n`);
  return 0;
}
