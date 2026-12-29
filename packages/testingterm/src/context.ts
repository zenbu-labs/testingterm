import { AsyncLocalStorage } from "node:async_hooks";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { PACKAGE_ROOT, version } from "./paths.ts";
import type { VideoMode } from "./types.ts";

export interface Step {
  at: number;
  action: string;
  terminal: string;
}

export interface Scope {
  name: string;
  file: string | null;
  artifacts: string;
  terminals: Set<{ close(): Promise<unknown>; failureArtifacts(): Promise<string[]> }>;
  // Isolated HOMEs of closed terminals kept for resume(); removed when the scope ends.
  homes: Set<string>;
  produced: string[];
  steps: Step[];
  started: number;
}

function stamp(): string {
  return new Date().toISOString().replace(/[:.]/g, "-").replace("T", "_").slice(0, 19);
}

function createSettings() {
  return {
    artifacts: process.env.TESTINGTERM_ARTIFACTS ?? path.join(os.tmpdir(), "testingterm", `run-${stamp()}-${process.pid}`),
    headed: process.env.TESTINGTERM_HEADED === "1",
    titleBar: process.env.TESTINGTERM_TITLE_BAR === "1",
    slowMo: Number(process.env.TESTINGTERM_SLOW_MO ?? 0),
    video: (process.env.TESTINGTERM_VIDEO ?? "off") as VideoMode,
    profile: process.env.TESTINGTERM_PROFILE === "1",
    timeout: Number(process.env.TESTINGTERM_TIMEOUT ?? 5000),
    theme: process.env.TESTINGTERM_THEME as string | undefined,
    capabilities: process.env.TESTINGTERM_CAPABILITIES as string | undefined,
  };
}

// Copies of different versions read each other's Shared.
interface Shared {
  root: string;
  settings: ReturnType<typeof createSettings>;
  rootScope: Scope;
  scopes: AsyncLocalStorage<Scope>;
  tests: unknown[];
  // The real paths of the files `run` was given.
  files: Set<string>;
  // Package roots of the copies besides the runner's already compared with it, so each is reported once.
  compared: Set<string>;
}

function createShared(): Shared {
  const settings = createSettings();
  return {
    root: PACKAGE_ROOT,
    settings,
    rootScope: {
      name: "script",
      file: null,
      artifacts: settings.artifacts,
      terminals: new Set(),
      homes: new Set(),
      produced: [],
      steps: [],
      started: Date.now(),
    },
    scopes: new AsyncLocalStorage<Scope>(),
    tests: [],
    files: new Set(),
    compared: new Set(),
  };
}

// Every copy of testingterm in a process (the CLI's and one a test file imports by path) shares this, so tests and terminals reach the runner whichever copy declared them.
const key = Symbol.for("testingterm");
const holder = globalThis as { [key]?: Shared };
export const shared = (holder[key] ??= createShared());
export const settings = shared.settings;
export const rootScope = shared.rootScope;
export const scopes = shared.scopes;

// The version of the testingterm package at `root` when it differs from this copy's, the first time each copy is compared with the runner's.
export function otherVersion(root: string): { root: string; version: string } | null {
  if (root === PACKAGE_ROOT) return null;
  const copy = root === shared.root ? PACKAGE_ROOT : root;
  if (shared.compared.has(copy)) return null;
  shared.compared.add(copy);
  const other = version(root);
  return other === version() ? null : { root, version: other };
}

const other = otherVersion(shared.root);
// fixme: placeholder copy
if (other) process.stderr.write(`testingterm: two versions are loaded, ${other.version} (${other.root}) and ${version()} (${PACKAGE_ROOT}); they share tests and terminals, but may not work together\n`);

// Makes `instanceof cls` true for instances made by any copy of testingterm in the process, so one copy's expect() accepts another's terminals.
export function shareInstanceof(cls: { prototype: object }, name: string) {
  const brand = Symbol.for(`testingterm.${name}`);
  (cls.prototype as Record<symbol, boolean>)[brand] = true;
  Object.defineProperty(cls, Symbol.hasInstance, {
    value(this: unknown, value: unknown): boolean {
      if (this !== cls) return Function.prototype[Symbol.hasInstance].call(this, value);
      return typeof value === "object" && value !== null && brand in value;
    },
  });
}

export interface CallSite {
  file: string;
  line: number;
}

const FRAME = /(?:\(|\bat (?:async )?)((?:file:\/\/)?\/[^()]*?):(\d+):\d+\)?$/;
const OWN_CODE = [path.join(PACKAGE_ROOT, "src") + path.sep, path.join(PACKAGE_ROOT, "dist") + path.sep];

// The user's line that the current call comes from: the outermost frame in a file `run` was given (the test file whose top level
// or test is running, even through helpers), else the nearest frame outside this copy's own src/ and dist/.
export function callSite(): CallSite | null {
  const limit = Error.stackTraceLimit;
  Error.stackTraceLimit = Infinity;
  const stack = new Error().stack ?? "";
  Error.stackTraceLimit = limit;
  let selected: CallSite | null = null;
  let nearest: CallSite | null = null;
  for (const frame of stack.split("\n").slice(1)) {
    const match = FRAME.exec(frame);
    if (!match) continue;
    const file = match[1].startsWith("file://") ? fileURLToPath(match[1]) : match[1];
    if (shared.files.has(file)) selected = { file, line: Number(match[2]) };
    else if (!nearest && !OWN_CODE.some((dir) => file.startsWith(dir))) nearest = { file, line: Number(match[2]) };
  }
  return selected ?? nearest;
}

export function currentScope(): Scope {
  return scopes.getStore() ?? rootScope;
}

export function safeName(name: string): string {
  return name.replace(/[^a-zA-Z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 60) || "terminal";
}
