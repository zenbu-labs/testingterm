import fs from "node:fs";
import module from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { currentScope, otherVersion, rootScope, safeName, scopes, settings, shared, type Scope } from "./context.ts";
import { PACKAGE_ROOT, engineBinary, version } from "./paths.ts";
import { Terminal } from "./terminal.ts";
import type { LaunchOptions } from "./types.ts";

export interface TestContext {
  // fixme: placeholder copy
  /** Start a program in a terminal that closes when the test ends. */
  launch(command?: string | string[] | LaunchOptions, options?: LaunchOptions): Terminal;
  // fixme: placeholder copy
  /** The test's name. */
  name: string;
  // fixme: placeholder copy
  /** Folder for this test's screenshots, videos and profiles. */
  artifacts: string;
}

export interface TestOptions {
  // fixme: placeholder copy
  /** Milliseconds before the test fails. Default: 30000. */
  timeout?: number;
  // fixme: placeholder copy
  /** Run the test again this many times when it fails. */
  retries?: number;
}

type TestFn = (context: TestContext) => unknown;

interface TestCase {
  name: string;
  fn: TestFn;
  file: string;
  only: boolean;
  skip: boolean;
  options: TestOptions;
}

export interface TestResult {
  file: string;
  name: string;
  status: "passed" | "failed" | "skipped";
  durationMs: number;
  attempts: number;
  error?: string;
  screen?: string;
  artifacts: string[];
}

export interface RunResult {
  ok: boolean;
  durationMs: number;
  artifacts: string;
  tests: TestResult[];
}

const registry = shared.tests as TestCase[];

// A test belongs to the outermost file on the stack that `run` was given, the one whose top level is running, even through helpers
// or another copy of testingterm. Without one on the stack, it belongs to the file being imported.
function ownerFile(): string {
  const limit = Error.stackTraceLimit;
  Error.stackTraceLimit = Infinity;
  const stack = new Error().stack ?? "";
  Error.stackTraceLimit = limit;
  let owner: string | null = null;
  for (const frame of stack.split("\n")) {
    const match = /\(?((?:file:\/\/)?\/[^():]+):\d+:\d+\)?\s*$/.exec(frame);
    if (!match) continue;
    const file = match[1].startsWith("file://") ? fileURLToPath(match[1]) : match[1];
    if (shared.files.has(file)) owner = file;
  }
  return owner ?? currentScope().file ?? "unknown";
}

function register(name: string, fn: TestFn, options: TestOptions, flags: { only?: boolean; skip?: boolean }) {
  registry.push({ name, fn, file: ownerFile(), only: Boolean(flags.only), skip: Boolean(flags.skip), options });
}

export interface TestFunction {
  (name: string, fn: TestFn, options?: TestOptions): void;
  // fixme: placeholder copy
  /** Run only the tests marked with `test.only` in this file. */
  only(name: string, fn: TestFn, options?: TestOptions): void;
  // fixme: placeholder copy
  /** Skip this test. */
  skip(name: string, fn: TestFn, options?: TestOptions): void;
}

// fixme: placeholder copy
/** Declare a test. Run test files with `testingterm run`. Terminals launched through the context close when the test ends. */
export const test: TestFunction = Object.assign((name: string, fn: TestFn, options: TestOptions = {}) => register(name, fn, options, {}), {
  only: (name: string, fn: TestFn, options: TestOptions = {}) => register(name, fn, options, { only: true }),
  skip: (name: string, fn: TestFn, options: TestOptions = {}) => register(name, fn, options, { skip: true }),
});

export function normalizeLaunch(command?: string | string[] | LaunchOptions, options: LaunchOptions = {}): LaunchOptions {
  if (command === undefined) return options;
  if (typeof command === "string" || Array.isArray(command)) return { ...options, command };
  return { ...command, ...options };
}

// The testingterm a folder's files would import from node_modules without the hook. Looked up while the tests wait on their
// terminals and reported after them: looking it up during the import cost a trivial run about 0.3ms.
const installed = new Map<string, string | null>();

function installedCopy(start: string): string | null {
  for (let dir = start; ; dir = path.dirname(dir)) {
    const candidate = path.join(dir, "node_modules", "testingterm");
    if (fs.existsSync(path.join(candidate, "package.json"))) return fs.realpathSync(candidate);
    if (path.dirname(dir) === dir) return null;
  }
}

function lookUpLater(dir: string) {
  if (installed.has(dir)) return;
  installed.set(dir, null);
  setImmediate(() => installed.set(dir, installedCopy(dir)));
}

async function reportOtherVersions() {
  await new Promise(setImmediate);
  for (const root of installed.values()) {
    const other = root ? otherVersion(root) : null;
    // fixme: placeholder copy
    if (other) process.stderr.write(`testingterm: ran tests with testingterm ${version()} (${PACKAGE_ROOT}), not the ${other.version} they would import (${other.root})\n`);
  }
}

let hooked = false;

export function hookResolution() {
  if (hooked) return;
  hooked = true;
  const built = path.join(PACKAGE_ROOT, "dist", "index.js");
  const entry = pathToFileURL(fs.existsSync(built) ? built : path.join(PACKAGE_ROOT, "src", "index.ts")).href;
  const registerHooks = (module as unknown as { registerHooks?: (hooks: unknown) => void }).registerHooks;
  registerHooks?.({
    resolve(specifier: string, context: { parentURL?: string }, next: (specifier: string, context: unknown) => unknown) {
      if (specifier !== "testingterm") return next(specifier, context);
      if (context.parentURL?.startsWith("file:")) {
        lookUpLater(path.dirname(fileURLToPath(context.parentURL)));
      }
      return { url: entry, shortCircuit: true, format: "module" };
    },
  });
}

function scopeFor(name: string, file: string | null, artifacts: string): Scope {
  return { name, file, artifacts, terminals: new Set(), homes: new Set(), produced: [], steps: [], started: Date.now() };
}

function describeError(error: unknown): { message: string; screen?: string } {
  if (error instanceof Error) {
    const screen = (error as { screen?: string }).screen;
    const clean = ["AssertionError", "LocatorError", "VerifyError", "EngineError", "TimeoutError"].includes(error.name);
    const message = clean ? error.message : (error.stack ?? error.message);
    return { message, screen };
  }
  return { message: String(error) };
}

async function finish(scope: Scope, failed: boolean, error?: unknown): Promise<string[]> {
  const produced = [...scope.produced];
  const culprit = (error as { terminal?: unknown } | null)?.terminal;
  for (const terminal of [...scope.terminals]) {
    if (failed && (!culprit || culprit === terminal)) produced.push(...(await terminal.failureArtifacts().catch(() => [])));
    const summary = (await (terminal as unknown as Terminal).close({ keepVideo: failed }).catch(() => ({}))) as { video?: string; profile?: string };
    if (summary.video) produced.push(summary.video);
    if (summary.profile) produced.push(summary.profile);
  }
  for (const home of scope.homes) fs.rmSync(home, { recursive: true, force: true });
  scope.homes.clear();
  // close() lists clips that were still recording in scope.produced, after the copy above was taken.
  return [...new Set([...produced, ...scope.produced])].filter((file) => fs.existsSync(file));
}

async function withTimeout<T>(promise: Promise<T>, ms: number, name: string): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  try {
    return await Promise.race([
      promise,
      // fixme: placeholder copy
      new Promise<T>((_, reject) => {
        timer = setTimeout(() => {
          const error = new Error(`test "${name}" timed out after ${ms}ms`);
          error.name = "TimeoutError";
          reject(error);
        }, ms);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

async function runCase(test: TestCase, root: string, defaults: { retries: number; timeout: number }): Promise<TestResult> {
  const base = path.basename(test.file).replace(/\.[^.]+$/, "");
  const started = Date.now();
  if (test.skip) return { file: test.file, name: test.name, status: "skipped", durationMs: 0, attempts: 0, artifacts: [] };
  const retries = test.options.retries ?? defaults.retries;
  let last: TestResult | null = null;
  for (let attempt = 1; attempt <= retries + 1; attempt++) {
    const artifacts = path.join(root, safeName(`${base}-${test.name}${attempt > 1 ? `-retry${attempt - 1}` : ""}`));
    fs.mkdirSync(artifacts, { recursive: true });
    const scope = scopeFor(test.name, test.file, artifacts);
    const context: TestContext = {
      name: test.name,
      artifacts,
      launch: (command, options) => scopes.run(scope, () => Terminal.launch(normalizeLaunch(command, options))),
    };
    let error: unknown = null;
    try {
      await scopes.run(scope, () => withTimeout(Promise.resolve().then(() => test.fn(context)), test.options.timeout ?? defaults.timeout, test.name));
    } catch (caught) {
      error = caught;
    }
    const files = await finish(scope, error !== null, error);
    if (error === null) return { file: test.file, name: test.name, status: "passed", durationMs: Date.now() - started, attempts: attempt, artifacts: files };
    const described = describeError(error);
    last = { file: test.file, name: test.name, status: "failed", durationMs: Date.now() - started, attempts: attempt, error: described.message, screen: described.screen, artifacts: files };
  }
  return last!;
}

export interface RunOptions {
  artifacts: string;
  retries: number;
  timeout: number;
  workers: number;
  grep?: RegExp;
  onResult?: (result: TestResult) => void;
}

async function runFile(absolute: string, options: RunOptions): Promise<TestResult[]> {
  const base = path.basename(absolute).replace(/\.[^.]+$/, "");
  const scope = scopeFor(base, absolute, path.join(options.artifacts, safeName(base)));
  fs.mkdirSync(scope.artifacts, { recursive: true });
  const started = Date.now();
  let error: unknown = null;
  try {
    await scopes.run(scope, () => import(pathToFileURL(absolute).href));
  } catch (caught) {
    error = caught;
  }
  // A file another test file imported first was evaluated then, and declared its tests under its own name.
  const declared = registry.filter((t) => t.file === absolute);
  const results: TestResult[] = [];
  const scriptFailed = error !== null;
  if (declared.length === 0 || scriptFailed) {
    const files = await finish(scope, scriptFailed, error);
    const described = scriptFailed ? describeError(error) : null;
    const result: TestResult = {
      file: absolute,
      name: base,
      status: scriptFailed ? "failed" : "passed",
      durationMs: Date.now() - started,
      attempts: 1,
      error: described?.message,
      screen: described?.screen,
      artifacts: files,
    };
    options.onResult?.(result);
    results.push(result);
    if (declared.length === 0) return results;
  } else {
    await finish(scope, false);
  }
  const only = declared.some((t) => t.only);
  for (const test of declared) {
    const selected = (!only || test.only) && (!options.grep || options.grep.test(test.name));
    if (!selected && options.grep && !only) continue;
    const result = selected ? await runCase(test, scope.artifacts, options) : { file: absolute, name: test.name, status: "skipped" as const, durationMs: 0, attempts: 0, artifacts: [] };
    options.onResult?.(result);
    results.push(result);
  }
  return results;
}

export async function runFiles(files: string[], options: RunOptions): Promise<RunResult> {
  hookResolution();
  try {
    // Finds the engine now, so a first-run download happens before any test's timeout starts.
    engineBinary(settings.headed);
  } catch {}
  // A symlink and its target are one file, run once.
  files = [...new Set(files.map((file) => fs.realpathSync(path.resolve(file))))];
  for (const file of files) shared.files.add(file);
  const started = Date.now();
  settings.artifacts = options.artifacts;
  rootScope.artifacts = options.artifacts;
  const queue = [...files];
  const results: TestResult[][] = [];
  const workers = Array.from({ length: Math.max(1, Math.min(options.workers, files.length)) }, async () => {
    for (let file = queue.shift(); file !== undefined; file = queue.shift()) {
      const index = files.indexOf(file);
      results[index] = await runFile(file, options);
    }
  });
  await Promise.all(workers);
  await reportOtherVersions();
  const tests = results.flat();
  return { ok: tests.every((t) => t.status !== "failed"), durationMs: Date.now() - started, artifacts: options.artifacts, tests };
}

export function evalFile(code: string, dir: string): string {
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, `eval-${process.pid}.mjs`);
  fs.writeFileSync(file, `import { launch, expect, test, Terminal } from "testingterm";\n${code}\n`);
  return file;
}

export function defaultWorkers(): number {
  return Math.max(1, Math.min(8, os.availableParallelism?.() ?? os.cpus().length));
}
