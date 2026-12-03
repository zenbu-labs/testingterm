import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";

function packageRoot(): string {
  let dir = import.meta.dirname;
  while (!fs.existsSync(path.join(dir, "package.json"))) {
    const parent = path.dirname(dir);
    if (parent === dir) return path.resolve(import.meta.dirname, "..");
    dir = parent;
  }
  return dir;
}

export const PACKAGE_ROOT = packageRoot();
export const TARGET = `${process.platform}-${process.arch}`;

function stateBase(): string {
  const configured = process.env.XDG_STATE_HOME;
  return configured && path.isAbsolute(configured) ? configured : path.join(os.homedir(), ".local", "state");
}

export const STATE_DIR = process.env.TESTINGTERM_STATE_DIR ?? path.join(stateBase(), "testingterm");
export const INSTANCES_DIR = path.join(STATE_DIR, "instances");
export const SOCKETS_DIR = process.env.TESTINGTERM_SOCKETS_DIR ?? path.join(os.tmpdir(), `testingterm-${process.getuid?.() ?? "user"}`);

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

export function engineBinary(headed = false): string {
  const name = headed ? "testingterm-engine-headed" : "testingterm-engine";
  const override = process.env[headed ? "TESTINGTERM_HEADED_ENGINE" : "TESTINGTERM_ENGINE"];
  if (override) return override;
  const cached = found.get(name);
  if (cached) return cached;
  const binary = candidates(name).find((file) => fs.existsSync(file));
  if (!binary) {
    // fixme: placeholder copy
    throw new Error(`testingterm has no ${name} for ${TARGET}. Reinstall testingterm, or build it with: pnpm engine`);
  }
  found.set(name, binary);
  return binary;
}

export function version(): string {
  try {
    return (JSON.parse(fs.readFileSync(path.join(PACKAGE_ROOT, "package.json"), "utf8")) as { version: string }).version;
  } catch {
    return "0.0.0";
  }
}
