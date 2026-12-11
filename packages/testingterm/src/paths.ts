import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

import { EngineError } from "./errors.ts";

function packageRootOf(start: string): string {
  let dir = start;
  while (!fs.existsSync(path.join(dir, "package.json"))) {
    const parent = path.dirname(dir);
    if (parent === dir) return path.resolve(start, "..");
    dir = parent;
  }
  return dir;
}

export const PACKAGE_ROOT = packageRootOf(import.meta.dirname);
export const TARGET = `${process.platform}-${process.arch}`;

function stateBase(): string {
  const configured = process.env.XDG_STATE_HOME;
  return configured && path.isAbsolute(configured) ? configured : path.join(os.homedir(), ".local", "state");
}

export const STATE_DIR = process.env.TESTINGTERM_STATE_DIR ?? path.join(stateBase(), "testingterm");
export const INSTANCES_DIR = path.join(STATE_DIR, "instances");
export const LOGS_DIR = path.join(STATE_DIR, "logs");
export const SOCKETS_DIR = process.env.TESTINGTERM_SOCKETS_DIR ?? path.join(os.tmpdir(), `testingterm-${process.getuid?.() ?? "user"}`);

const SUPPORTED = ["darwin-arm64", "darwin-x64", "linux-x64", "linux-arm64"];

function candidates(name: string): string[] {
  const list = [path.join(PACKAGE_ROOT, "engine", name)];
  try {
    const require = createRequire(import.meta.url);
    const manifest = require.resolve(`@zenbu-labs/testingterm-${TARGET}/package.json`);
    list.push(path.join(path.dirname(manifest), "bin", name));
  } catch {}
  list.push(path.join(PACKAGE_ROOT, "..", "..", "engine", "target", "release", name));
  return list;
}

const found = new Map<string, string>();
// A failed download is not retried for a minute, so every test in a run fails fast instead of each waiting on the registry.
let downloadFailed: { error: Error; at: number } | null = null;

export function engineBinary(headed = false): string {
  const name = headed ? "testingterm-engine-headed" : "testingterm-engine";
  const override = process.env[headed ? "TESTINGTERM_HEADED_ENGINE" : "TESTINGTERM_ENGINE"];
  if (override) return override;
  const cached = found.get(name);
  if (cached) return cached;
  const binary = candidates(name).find((file) => fs.existsSync(file)) ?? downloadEngines(name);
  found.set(name, binary);
  return binary;
}

// npm installs the engine as an optional platform package and quietly skips it when its download fails
// (the CDN can 404 for minutes after a release), so a missing engine is fetched from the registry on first use.
function downloadEngines(name: string): string {
  const v = version();
  const dir = path.join(STATE_DIR, "engines", v, TARGET);
  if (fs.existsSync(path.join(dir, name))) return path.join(dir, name);
  if (fs.existsSync(path.join(PACKAGE_ROOT, "src", "paths.ts"))) {
    // fixme: placeholder copy
    throw new EngineError(`testingterm has no ${name} for ${TARGET}. Build it with: pnpm engine`);
  }
  if (!SUPPORTED.includes(TARGET)) {
    // fixme: placeholder copy
    throw new EngineError(`testingterm ${v} has no engine for ${TARGET}; it runs on ${SUPPORTED.join(", ")}`);
  }
  const pkg = `@zenbu-labs/testingterm-${TARGET}`;
  if (!downloadFailed || Date.now() - downloadFailed.at > 60_000) {
    // fixme: placeholder copy
    process.stderr.write(`testingterm: ${pkg}@${v} is missing from this install; downloading it from the npm registry\n`);
    // launch() is synchronous, so the async download runs in a child node process that this waits for.
    const result = spawnSync(process.execPath, [path.join(PACKAGE_ROOT, "dist", "engine-fetch.js"), pkg, v, dir], {
      stdio: ["ignore", "pipe", "inherit"],
      encoding: "utf8",
      timeout: 100_000,
      env: { ...process.env, NODE_USE_ENV_PROXY: "1" },
    });
    if (result.status === 0 && fs.existsSync(path.join(dir, name))) return path.join(dir, name);
    // fixme: placeholder copy
    const reason = result.signal ? "it took longer than 100 seconds" : result.stdout?.trim() || result.error?.message || `exit code ${result.status}`;
    downloadFailed = { error: new Error(reason), at: Date.now() };
  }
  const curl = fs.existsSync(path.join(PACKAGE_ROOT, "runtime"));
  const fix = curl ? "curl -fsSL https://testingterm.sh/install | sh" : `npm install testingterm@${v}`;
  // fixme: placeholder copy
  throw new EngineError(
    [
      `testingterm ${v} is installed without its terminal engine for ${TARGET}: the install is incomplete (${pkg}@${v} is missing).`,
      `Downloading it failed: ${downloadFailed.error.message}`,
      `To fix it, install testingterm again: ${fix}`,
      `Or set ${name === "testingterm-engine" ? "TESTINGTERM_ENGINE" : "TESTINGTERM_HEADED_ENGINE"} to the path of a ${name} binary.`,
    ].join("\n"),
  );
}

export function version(root = PACKAGE_ROOT): string {
  try {
    return (JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")) as { version: string }).version;
  } catch {
    return "0.0.0";
  }
}
