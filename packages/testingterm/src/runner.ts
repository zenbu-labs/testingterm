import fs from "node:fs";
import module from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { callSite, currentScope, otherVersion, rootScope, safeName, scopes, settings, shared, type Scope } from "./context.ts";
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
  file: string | null;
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

// A test belongs to the outermost file `run` was given on its stack, even through helpers or another copy of testingterm.
// Without one on the stack, it belongs to the file being imported.
function ownerFile(): string | null {
  const site = callSite();
  return site && shared.files.has(site.file) ? site.file : currentScope().file;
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

function reportOtherVersions() {
  for (const root of installed.values()) {
    const other = root ? otherVersion(root) : null;
    // fixme: placeholder copy
    if (other) process.stderr.write(`testingterm: ran tests with testingterm ${version()} (${PACKAGE_ROOT}), not the ${other.version} they would import (${other.root})\n`);
  }
}

let hooked = false;
// A file run imports its own node:process: the real one's named `argv` export is a single binding several files can't share.
const PROCESS_FACADE = "testingterm-process:";

export function hookResolution() {
  if (hooked) return;
  hooked = true;
  const built = path.join(PACKAGE_ROOT, "dist", "index.js");
  const entry = pathToFileURL(fs.existsSync(built) ? built : path.join(PACKAGE_ROOT, "src", "index.ts")).href;
  const registerHooks = (module as unknown as { registerHooks?: (hooks: unknown) => void }).registerHooks;
  registerHooks?.({
    resolve(specifier: string, context: { parentURL?: string; conditions?: string[] }, next: (specifier: string, context: unknown) => unknown) {
      if (specifier === "node:process" || specifier === "process") {
        const parent = context.parentURL?.startsWith("file:") ? fileURLToPath(context.parentURL) : null;
        if (!parent || !shared.files.has(parent) || !context.conditions?.includes("import")) return next(specifier, context);
        return { url: `${PROCESS_FACADE}${encodeURIComponent(parent)}`, shortCircuit: true, format: "module" };
      }
      if (specifier !== "testingterm") return next(specifier, context);
      if (context.parentURL?.startsWith("file:")) {
        lookUpLater(path.dirname(fileURLToPath(context.parentURL)));
      }
      return { url: entry, shortCircuit: true, format: "module" };
    },
    load(url: string, context: unknown, next: (url: string, context: unknown) => unknown) {
      if (!url.startsWith(PROCESS_FACADE)) return next(url, context);
      // Evaluated while the importing file loads, so `argv` is the one for the file being loaded.
      const source = 'export * from "node:process"; export { default } from "node:process"; export const argv = process.argv;';
      return { format: "module", shortCircuit: true, source };
    },
  });
}

function baseName(file: string): string {
  return path.basename(file).replace(/\.[^.]+$/, "");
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
  const terminals = [...scope.terminals];
  for (const terminal of terminals) {
    if (failed && (!culprit || culprit === terminal)) produced.push(...(await terminal.failureArtifacts().catch(() => [])));
  }
  // Closed together, so no program runs on, into its own video, while another terminal's is encoded.
  const summaries = await Promise.all(
    terminals.map((terminal) => (terminal as unknown as Terminal).close({ keepVideo: failed }).catch((): { video?: string; profile?: string } => ({}))),
  );
  for (const summary of summaries) {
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

async function runCase(test: TestCase, file: string, root: string, defaults: { retries: number; timeout: number }): Promise<TestResult> {
  const base = baseName(file);
  const started = Date.now();
  if (test.skip) return { file, name: test.name, status: "skipped", durationMs: 0, attempts: 0, artifacts: [] };
  const retries = test.options.retries ?? defaults.retries;
  let last: TestResult | null = null;
  for (let attempt = 1; attempt <= retries + 1; attempt++) {
    const artifacts = path.join(root, safeName(`${base}-${test.name}${attempt > 1 ? `-retry${attempt - 1}` : ""}`));
    fs.mkdirSync(artifacts, { recursive: true });
    const scope = scopeFor(test.name, file, artifacts);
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
    if (error === null) return { file, name: test.name, status: "passed", durationMs: Date.now() - started, attempts: attempt, artifacts: files };
    const described = describeError(error);
    last = { file, name: test.name, status: "failed", durationMs: Date.now() - started, attempts: attempt, error: described.message, screen: described.screen, artifacts: files };
  }
  return last!;
}

export interface RunOptions {
  artifacts: string;
  retries: number;
  timeout: number;
  workers: number;
  // The arguments every file sees after its own path in process.argv.
  args: string[];
  grep?: RegExp;
  onResult?: (result: TestResult) => void;
}

// Tests runFile has taken from the registry: the ones a file declared while it loaded, and late ones already reported.
const taken = new Set<TestCase>();

// Files with a test.only, whose other tests don't run.
const onlyFiles = new Set<string>();

// Takes the tests declared for `file` (or for any file, or none, when it is undefined) that runFile never took, and returns the
// ones that would have run: a late test.skip, a test --grep leaves out, or a plain test in a file with test.only would not have.
function takeLate(file: string | undefined, grep: RegExp | undefined): TestCase[] {
  const late = registry.filter((t) => !taken.has(t) && (file === undefined || t.file === file));
  for (const t of late) taken.add(t);
  return late.filter((t) => !t.skip && (!grep || grep.test(t.name)) && (t.only || !t.file || !onlyFiles.has(t.file)));
}

// fixme: placeholder copy
function neverRanMessage(tests: TestCase[], why: string): string {
  // A test declared inside a retried test is declared again on every attempt.
  const names = [...new Set(tests.map((t) => t.name))];
  return `${names.length === 1 ? "1 test" : `${names.length} tests`} never ran: ${names.map((name) => JSON.stringify(name)).join(", ")}. ${why}. Call test() at the top level of the test file, or in a helper the file calls at its top level.`;
}

function lateMessage(file: string, tests: TestCase[]): string {
  // fixme: placeholder copy
  return neverRanMessage(tests, `test() was called after ${path.basename(file)} finished loading (in a callback, or inside another test)`);
}

function lateFailure(file: string, tests: TestCase[]): TestResult {
  return { file, name: baseName(file), status: "failed", durationMs: 0, attempts: 0, error: lateMessage(file, tests), artifacts: [] };
}

// A test() a file calls from a callback usually comes soon after the file loaded. While the file could still have a setTimeout(0)
// pending (due 1ms after it loaded; 3ms allows for the millisecond clock) or an fs call in flight (up to 20ms), waits for it, then
// lets the event loop go round once.
async function settle(loaded: number) {
  let pending = process.getActiveResourcesInfo();
  const waiting = () => {
    const now = Date.now();
    return (now < loaded + 3 && pending.some((r) => r === "Timeout" || r === "Immediate")) || (now < loaded + 20 && pending.some((r) => r.startsWith("FSReq")));
  };
  if (!pending.some((r) => r === "Timeout" || r === "Immediate" || r.startsWith("FSReq"))) return;
  while (waiting()) {
    await new Promise((resolve) => setTimeout(resolve, 1));
    pending = process.getActiveResourcesInfo();
  }
  await new Promise(setImmediate);
  await new Promise(setImmediate);
}

async function runFile(absolute: string, options: RunOptions): Promise<TestResult[]> {
  const base = baseName(absolute);
  const scope = scopeFor(base, absolute, path.join(options.artifacts, safeName(base)));
  fs.mkdirSync(scope.artifacts, { recursive: true });
  const started = Date.now();
  let error: unknown = null;
  try {
    await scopes.run(scope, () => import(pathToFileURL(absolute).href));
  } catch (caught) {
    error = caught;
  }
  const loaded = Date.now();
  // A file another test file imported first was evaluated then, and declared its tests under its own name.
  const declared = registry.filter((t) => t.file === absolute);
  for (const test of declared) taken.add(test);
  const results: TestResult[] = [];
  const scriptFailed = error !== null;
  if (declared.length === 0 || scriptFailed) {
    const files = await finish(scope, scriptFailed, error);
    const described = scriptFailed ? describeError(error) : null;
    let result: TestResult = {
      file: absolute,
      name: base,
      status: scriptFailed ? "failed" : "passed",
      durationMs: Date.now() - started,
      attempts: 1,
      error: described?.message,
      screen: described?.screen,
      artifacts: files,
    };
    if (declared.length === 0 && !scriptFailed) {
      await settle(loaded);
      const late = takeLate(absolute, options.grep);
      if (late.length) result = { ...result, status: "failed", error: lateMessage(absolute, late) };
    }
    options.onResult?.(result);
    results.push(result);
    if (declared.length === 0) return results;
  } else {
    await finish(scope, false);
  }
  const only = declared.some((t) => t.only);
  if (only) onlyFiles.add(absolute);
  for (const test of declared) {
    const selected = (!only || test.only) && (!options.grep || options.grep.test(test.name));
    if (!selected && options.grep && !only) continue;
    const result = selected ? await runCase(test, absolute, scope.artifacts, options) : { file: absolute, name: test.name, status: "skipped" as const, durationMs: 0, attempts: 0, artifacts: [] };
    options.onResult?.(result);
    results.push(result);
  }
  await settle(loaded);
  const late = takeLate(absolute, options.grep);
  if (late.length) {
    const result = lateFailure(absolute, late);
    options.onResult?.(result);
    results.push(result);
  }
  return results;
}

// Each file sees the process.argv `node <file> <args>` would give it. Files run at once in this one process, so with several, argv
// is the one for the file in the async context of the code reading it; code that lost that context sees the CLI's own script.
function giveArgv(files: Map<string, string>, args: string[]) {
  const argvs = new Map([...files].map(([real, given]) => [real, [process.execPath, given, ...args]]));
  let outside = [process.execPath, process.argv[1], ...args];
  const only = argvs.size === 1 ? [...argvs.keys()][0] : null;
  const key = () => only ?? currentScope().file ?? "";
  Object.defineProperty(process, "argv", {
    configurable: true,
    enumerable: true,
    get: () => argvs.get(key()) ?? outside,
    set: (value: string[]) => {
      if (argvs.has(key())) argvs.set(key(), value);
      else outside = value;
    },
  });
}

export async function runFiles(files: string[], options: RunOptions): Promise<RunResult> {
  hookResolution();
  try {
    // Finds the engine now, so a first-run download happens before any test's timeout starts.
    engineBinary(settings.headed);
  } catch {}
  // A symlink and its target are one file, run once.
  const given = new Map<string, string>();
  for (const file of files) {
    const real = fs.realpathSync(path.resolve(file));
    if (!given.has(real)) given.set(real, path.resolve(file));
  }
  files = [...given.keys()];
  for (const file of files) shared.files.add(file);
  giveArgv(given, options.args);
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
  // Lets the lookups of installed copies finish.
  await new Promise(setImmediate);
  // A file that finished early can still have declared a test late, while other files ran.
  for (const [index, file] of files.entries()) {
    const late = takeLate(file, options.grep);
    if (late.length === 0) continue;
    const result = lateFailure(file, late);
    results[index].push(result);
    options.onResult?.(result);
  }
  const unowned = takeLate(undefined, options.grep);
  if (unowned.length) {
    // fixme: placeholder copy
    const result: TestResult = { file: "unknown", name: "tests without a file", status: "failed", durationMs: 0, attempts: 0, error: neverRanMessage(unowned, "testingterm run could not tell which test file called test()"), artifacts: [] };
    results.push([result]);
    options.onResult?.(result);
  }
  reportOtherVersions();
  // The run has printed its results by the time a test() from a later callback comes in; it can still fail the exit code.
  process.once("exit", () => {
    const after = takeLate(undefined, options.grep);
    if (after.length === 0) return;
    // fixme: placeholder copy
    process.stderr.write(`testingterm: ${neverRanMessage(after, "test() was called after the run finished")}\n`);
    process.exitCode = 1;
  });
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
