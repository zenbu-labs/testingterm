import fs from "node:fs";
import path from "node:path";
import os from "node:os";

import { settings } from "../context.ts";
import { defaultWorkers, evalFile, runFiles, type TestResult } from "../runner.ts";
import type { Args } from "./args.ts";
import { UsageError } from "./args.ts";

const color = process.stdout.isTTY && !process.env.NO_COLOR;
const paint = (code: string, text: string) => (color ? `\x1b[${code}m${text}\x1b[0m` : text);

const TEST_FILE = /\.(test|spec)\.[cm]?[jt]s$/;
const skipped = (name: string) => name === "node_modules" || (name.startsWith(".") && name !== "." && name !== "..");
const isFile = (file: string) => fs.statSync(file, { throwIfNoEntry: false })?.isFile() ?? false;

function testFilesIn(dir: string): string[] {
  const found: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (skipped(entry.name)) continue;
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) found.push(...testFilesIn(file));
    else if (TEST_FILE.test(entry.name) && isFile(file)) found.push(file);
  }
  return found.sort();
}

// Expanded here, not by the shell, so quoted patterns and ** work the same everywhere.
export function resolveTestFiles(args: string[], cwd = process.cwd()): string[] {
  const files = new Set<string>();
  for (const arg of args) {
    const target = path.resolve(cwd, arg);
    const stat = fs.statSync(target, { throwIfNoEntry: false });
    let matched: string[];
    if (stat?.isDirectory()) {
      matched = testFilesIn(target);
      // fixme: placeholder copy
      if (!matched.length) throw new UsageError(`no test files in ${arg} (looked for *.test.* and *.spec.* files)`);
    } else if (stat) {
      matched = [target];
    } else if (/[*?[{]|[+@!]\(/.test(arg)) {
      const named = new Set(arg.split(/[\\/]/));
      matched = fs
        .globSync(arg, { cwd, exclude: (name: string) => skipped(path.basename(name)) && !named.has(path.basename(name)) })
        .map((file) => path.resolve(cwd, file))
        .filter(isFile)
        .sort();
      // fixme: placeholder copy
      if (!matched.length) throw new UsageError(`no files match ${arg}`);
    } else {
      // fixme: placeholder copy
      throw new UsageError(`no such file or directory: ${arg}`);
    }
    for (const file of matched) files.add(file);
  }
  return [...files];
}

function indent(text: string, by = "    "): string {
  return text.split("\n").map((line) => `${by}${line}`).join("\n");
}

function line(result: TestResult, single: boolean): string {
  // fixme: placeholder copy
  const file = path.basename(result.file).startsWith("eval-") ? "inline script" : path.relative(process.cwd(), result.file);
  const name = single ? file : `${file} › ${result.name}`;
  const time = paint("2", `(${result.durationMs}ms${result.attempts > 1 ? `, ${result.attempts} attempts` : ""})`);
  if (result.status === "skipped") return `${paint("33", "-")} ${name} ${paint("2", "skipped")}`;
  if (result.status === "passed") {
    const files = result.artifacts.length ? `\n${indent(result.artifacts.join("\n"))}` : "";
    return `${paint("32", "✓")} ${name} ${time}${files}`;
  }
  const parts = [`${paint("31", "✗")} ${name} ${time}`, indent(result.error ?? "failed")];
  if (result.screen && !result.error?.includes("screen:")) parts.push(indent(`screen:\n${indent(result.screen.split("\n").slice(0, 40).join("\n"), "  ")}`));
  if (result.artifacts.length) parts.push(indent(`artifacts:\n${indent(result.artifacts.join("\n"), "  ")}`));
  return parts.join("\n");
}

export async function runCommand(args: Args): Promise<number> {
  const code = args.value("-e", "--eval");
  const headed = args.flag("--headed");
  const titleBar = args.flag("--title-bar");
  const slowMo = args.number("--slow-mo");
  const video = args.value("--video");
  const profile = args.flag("--profile");
  const out = args.value("--out");
  const timeout = args.number("--timeout");
  const testTimeout = args.number("--test-timeout");
  const retries = args.number("--retries") ?? 0;
  const workers = args.number("--workers") ?? defaultWorkers();
  const grep = args.value("--grep");
  const json = args.flag("--json");
  const theme = args.value("--theme");
  const capabilities = args.value("--capabilities");
  const files = args.positional();
  // fixme: placeholder copy
  if (video && !["on", "off", "retain-on-failure"].includes(video)) throw new UsageError("--video must be on, off or retain-on-failure");
  // fixme: placeholder copy
  if (!code && files.length === 0) throw new UsageError("needs test files or -e <code>");
  const artifacts = path.resolve(out ?? settings.artifacts);
  if (headed) settings.headed = true;
  if (titleBar) settings.titleBar = true;
  if (slowMo !== undefined) settings.slowMo = slowMo;
  if (video) settings.video = video as typeof settings.video;
  if (profile) settings.profile = true;
  if (timeout !== undefined) settings.timeout = timeout;
  if (theme) settings.theme = theme;
  if (capabilities) settings.capabilities = capabilities;
  const targets = code ? [evalFile(code, path.join(os.tmpdir(), "testingterm", "eval"))] : resolveTestFiles(files);
  const single = targets.length === 1;
  const result = await runFiles(targets, {
    artifacts,
    retries,
    timeout: testTimeout ?? 30_000,
    workers,
    args: args.passthrough,
    grep: grep ? new RegExp(grep) : undefined,
    onResult: json ? undefined : (r) => process.stdout.write(`${line(r, single && r.name === path.basename(r.file).replace(/\.[^.]+$/, ""))}\n`),
  });
  if (json) {
    process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
    return result.ok ? 0 : 1;
  }
  const passed = result.tests.filter((t) => t.status === "passed").length;
  const failed = result.tests.filter((t) => t.status === "failed").length;
  const skipped = result.tests.filter((t) => t.status === "skipped").length;
  const summary = [`${passed} passed`, failed ? paint("31", `${failed} failed`) : "", skipped ? `${skipped} skipped` : ""].filter(Boolean).join(", ");
  // fixme: placeholder copy
  process.stdout.write(`\n${summary} in ${result.durationMs}ms\nartifacts: ${artifacts}\n`);
  return result.ok ? 0 : 1;
}
