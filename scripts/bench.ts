import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";

// fixme: placeholder copy
const USAGE = `Time a trivial testingterm run: launch "echo hello", wait for its text, take a screenshot, exit.

usage: node scripts/bench.ts [options]

  --against <x>     also time another testingterm: a version from npm (0.0.20, latest),
                    a package folder, or a dist/cli/main.js
  --rounds <n>      interleaved rounds (default 7)
  --runs <n>        runs of each command per round (default 15)
  --budget <ms>     exit 1 when this checkout's median is over <ms>
  --foreground      on macOS, run at normal priority through launchd (for agent sessions,
                    which macOS runs at background priority)
  --json            print the results as JSON

Reports the whole process's wall time (median, p10, p90) next to a bare \`node -e ''\`.
The difference is testingterm's own time.
`;

const ROOT = path.resolve(import.meta.dirname, "..");
const { values } = parseArgs({
  options: {
    against: { type: "string" },
    rounds: { type: "string", default: "7" },
    runs: { type: "string", default: "15" },
    budget: { type: "string" },
    foreground: { type: "boolean", default: false },
    json: { type: "boolean", default: false },
    help: { type: "boolean", short: "h", default: false },
  },
});
if (values.help) {
  process.stdout.write(USAGE);
  process.exit(0);
}

function priority(): number | null {
  if (process.platform !== "darwin") return null;
  return Number(execFileSync("ps", ["-o", "pri=", "-p", String(process.pid)], { encoding: "utf8" }).trim());
}

// macOS runs processes started by background apps (agent sessions, daemons) at background priority, where node alone takes ~5x longer. launchd starts jobs at normal priority.
async function runInForeground(): Promise<never> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-bench-"));
  const out = path.join(dir, "out");
  const err = path.join(dir, "err");
  const code = path.join(dir, "code");
  const label = `testingterm.bench.${process.pid}`;
  const args = process.argv.slice(1).filter((arg) => arg !== "--foreground");
  const quote = (s: string) => `'${s.replaceAll("'", `'\\''`)}'`;
  const env = Object.entries(process.env).filter(([key]) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(key)).map(([key, value]) => `export ${key}=${quote(value ?? "")}`);
  // launchctl submit makes a KeepAlive job, so the script removes its own job once it has written the exit code.
  const lines = ["#!/bin/sh", ...env, `cd ${quote(process.cwd())}`, `${[process.execPath, ...process.execArgv, ...args].map(quote).join(" ")} > ${quote(out)} 2> ${quote(err)}`, `echo $? > ${quote(`${code}.tmp`)}`, `mv ${quote(`${code}.tmp`)} ${quote(code)}`, `exec launchctl remove ${label}`];
  const script = path.join(dir, "run.sh");
  fs.writeFileSync(script, `${lines.join("\n")}\n`, { mode: 0o700 });
  const cleanup = () => {
    spawnSync("launchctl", ["remove", label], { stdio: "ignore" });
    fs.rmSync(dir, { recursive: true, force: true });
  };
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) {
    process.once(signal, () => {
      cleanup();
      process.exit(128 + os.constants.signals[signal]);
    });
  }
  execFileSync("launchctl", ["submit", "-l", label, "--", script]);
  const deadline = Date.now() + 30 * 60_000;
  while (!fs.existsSync(code) && Date.now() < deadline) await new Promise((resolve) => setTimeout(resolve, 200));
  const status = fs.existsSync(code) ? Number(fs.readFileSync(code, "utf8")) : null;
  process.stdout.write(fs.existsSync(out) ? fs.readFileSync(out, "utf8") : "");
  process.stderr.write(fs.existsSync(err) ? fs.readFileSync(err, "utf8") : "");
  cleanup();
  // fixme: placeholder copy
  if (status === null) process.stderr.write("bench: the launchd job did not finish within 30 minutes\n");
  process.exit(status ?? 1);
}

function usage(message: string): never {
  process.stderr.write(`bench: ${message}\n\n${USAGE}`);
  process.exit(2);
}

function count(name: string, value: string): number {
  const parsed = Number(value);
  // fixme: placeholder copy
  if (!Number.isSafeInteger(parsed) || parsed < 1) usage(`--${name} must be a whole number of at least 1, not ${value}`);
  return parsed;
}
const rounds = count("rounds", values.rounds!);
const runs = count("runs", values.runs!);
const budget = values.budget === undefined ? undefined : Number(values.budget);
// fixme: placeholder copy
if (budget !== undefined && !(Number.isFinite(budget) && budget > 0)) usage(`--budget must be a number of milliseconds, not ${values.budget}`);

if (values.foreground && process.platform === "darwin") await runInForeground();

function cliOf(target: string): string {
  if (!fs.existsSync(target) && /^(\d+\.\d+\.\d+(-[\w.]+)?|latest)$/.test(target)) {
    const dir = path.join(os.homedir(), ".cache", "testingterm-bench", target);
    const main = path.join(dir, "node_modules", "testingterm", "dist", "cli", "main.js");
    if (target === "latest" || !fs.existsSync(main)) {
      fs.mkdirSync(dir, { recursive: true });
      execFileSync("npm", ["install", "--prefix", dir, "--no-save", "--no-audit", "--no-fund", `testingterm@${target}`], { stdio: ["ignore", "ignore", "inherit"] });
    }
    return main;
  }
  const resolved = path.resolve(target);
  return fs.statSync(resolved).isDirectory() ? path.join(resolved, "dist", "cli", "main.js") : resolved;
}

const work = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-bench-"));
const test = path.join(work, "trivial.test.mjs");
fs.writeFileSync(
  test,
  `import { test } from "testingterm";
test("trivial", async ({ launch }) => {
  const term = launch("echo hello");
  await term.waitForText("hello");
  await term.screenshot();
});
`,
);
const artifacts = path.join(work, "artifacts");

interface Command {
  label: string;
  argv: string[];
}

const commands: Command[] = [{ label: "node -e ''", argv: ["-e", ""] }];
const own = cliOf(path.join(ROOT, "packages", "testingterm"));
const newest = (dir: string): number => Math.max(...fs.readdirSync(dir, { withFileTypes: true }).map((entry) => (entry.isDirectory() ? newest(path.join(dir, entry.name)) : fs.statSync(path.join(dir, entry.name)).mtimeMs)));
// fixme: placeholder copy
if (!fs.existsSync(own) || newest(path.join(ROOT, "packages", "testingterm", "src")) > fs.statSync(own).mtimeMs) {
  process.stderr.write("bench: packages/testingterm/src is newer than its build; run pnpm build first\n");
  process.exit(1);
}
commands.push({ label: "this checkout", argv: [own, "run", test, "--out", artifacts] });
if (values.against) commands.push({ label: values.against, argv: [cliOf(values.against), "run", test, "--out", artifacts] });

for (const command of commands.slice(1)) {
  const result = spawnSync(process.execPath, command.argv, { cwd: work, encoding: "utf8" });
  if (result.status !== 0) {
    // fixme: placeholder copy
    process.stderr.write(`bench: ${command.label} failed:\n${result.stdout}${result.stderr}`);
    process.exit(1);
  }
}

const times = new Map<Command, number[]>(commands.map((command) => [command, []]));
for (let round = 0; round < rounds; round++) {
  for (const command of commands) {
    for (let run = 0; run < runs; run++) {
      const started = performance.now();
      const { status } = spawnSync(process.execPath, command.argv, { cwd: work, stdio: "ignore" });
      times.get(command)!.push(performance.now() - started);
      fs.rmSync(artifacts, { recursive: true, force: true });
      if (status !== 0) {
        // fixme: placeholder copy
        process.stderr.write(`bench: ${command.label} exited with ${status} in round ${round + 1}\n`);
        process.exit(1);
      }
    }
  }
}
fs.rmSync(work, { recursive: true, force: true });

const quantile = (sorted: number[], q: number) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * q))];
const stats = commands.map((command) => {
  const list = [...times.get(command)!].sort((a, b) => a - b);
  const median = (list[Math.floor((list.length - 1) / 2)] + list[Math.floor(list.length / 2)]) / 2;
  return { label: command.label, median, p10: quantile(list, 0.1), p90: quantile(list, 0.9), runs: list.length };
});
const node = stats[0].median;
const pri = priority();
const background = pri !== null && pri < 20;

if (values.json) {
  process.stdout.write(`${JSON.stringify({ node: process.version, platform: `${process.platform}-${process.arch}`, priority: pri, background, results: stats.map((s, i) => (i === 0 ? s : { ...s, own: s.median - node })) }, null, 2)}\n`);
} else {
  const ms = (value: number) => value.toFixed(1).padStart(7);
  const width = Math.max(...stats.map((s) => s.label.length));
  // fixme: placeholder copy
  const lines = [
    `trivial testingterm run (launch "echo hello", waitForText, screenshot), whole process wall time in ms`,
    `node ${process.version}, ${process.platform}-${process.arch}, ${rounds} interleaved rounds of ${runs} runs`,
    "",
    `${"".padEnd(width)}  median      p10      p90   testingterm's own`,
    ...stats.map((s, i) => `${s.label.padEnd(width)}  ${ms(s.median)}  ${ms(s.p10)}  ${ms(s.p90)}${i === 0 ? "" : `  ${ms(s.median - node)}`}`),
  ];
  // fixme: placeholder copy
  if (background) lines.push("", `warning: this process runs at background priority (PRI ${pri}). macOS throttles it,`, "so every number is several times too high. Use --foreground.");
  process.stdout.write(`${lines.join("\n")}\n`);
}

if (budget !== undefined && stats[1].median > budget) {
  // fixme: placeholder copy
  process.stderr.write(`bench: this checkout's median ${stats[1].median.toFixed(1)}ms is over the ${values.budget}ms budget\n`);
  process.exit(1);
}
