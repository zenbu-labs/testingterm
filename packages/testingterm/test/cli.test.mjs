import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

const cli = path.join(import.meta.dirname, "..", "dist", "cli", "main.js");
const state = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-cli-"));
const env = { ...process.env, TESTINGTERM_STATE_DIR: state };
const tt = (...args) => execFileSync(process.execPath, [cli, ...args], { env, encoding: "utf8" });
const ttStatus = (...args) => spawnSync(process.execPath, [cli, ...args], { env, encoding: "utf8" });
const menu = path.join(import.meta.dirname, "fixtures", "menu.mjs");

test("help lists commands", () => {
  assert.match(tt("--help"), /Usage: testingterm <command>/);
  assert.match(tt("press", "--help"), /ctrl\+c/);
});

test("step by step session", () => {
  const id = tt("new", "--name", "menu", "--", "node", menu).split("\n")[0].trim();
  try {
    assert.match(tt("wait", "--text", "demo menu"), /^ok after/);
    assert.match(tt("screen"), /alt screen · mouse on/);
    assert.match(tt("ls"), new RegExp(id));
    tt("press", "Down", "Enter");
    tt("wait", "--text", "You picked Run tests");
    assert.match(tt("find", "Deploy"), /row 4 col 4/);
    assert.match(tt("click", "--text", "Deploy"), /clicked "Deploy"/);
    tt("wait", "--text", "You picked Deploy");
    const shot = path.join(state, "shot.png");
    assert.match(tt("screenshot", shot), /shot\.png/);
    assert.ok(fs.statSync(shot).size > 1000);
    const failed = ttStatus("wait", "--text", "not there", "--timeout", "100");
    assert.equal(failed.status, 1);
    assert.match(failed.stderr, /timed out/);
  } finally {
    tt("close", "--id", id);
  }
  assert.match(tt("ls"), /no terminals running/);
});

test("clipboard command reads and sets the in-memory clipboard", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "clipboard.mjs");
  const id = tt("new", "--enable", "clipboard-read", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "ready");
    assert.equal(ttStatus("clipboard").status, 1);
    tt("press", "y");
    tt("wait", "--text", "copied");
    assert.equal(tt("clipboard").trim(), "second line");
    tt("clipboard", "from the cli");
    tt("press", "p");
    assert.match(tt("wait", "--text", "from the cli"), /^ok after/);
    tt("clipboard", "a\\eb");
    assert.equal(tt("clipboard").trim(), "a\\x1bb");
    assert.equal(tt("clipboard", "--json").trim(), JSON.stringify("a\x1bb"));
    tt("clipboard", "");
    assert.equal(tt("clipboard", "--json").trim(), '""');
  } finally {
    tt("close", "--id", id);
  }
});

test("run expands quoted globs and directories itself", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-glob-"));
  const write = (file) => {
    fs.mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
    fs.writeFileSync(path.join(dir, file), `import { test } from "testingterm";\ntest("${file}", () => {});\n`);
  };
  for (const file of ["t/a.test.mjs", "t/sub/b.spec.ts", "t/helper.mjs", "t/node_modules/x/c.test.mjs", "t/.cache/d.test.mjs"]) write(file);
  const run = (...args) => spawnSync(process.execPath, [cli, "run", "--json", ...args], { env, cwd: dir, encoding: "utf8" });
  const names = (result) => JSON.parse(result.stdout).tests.map((t) => t.name).sort();
  assert.deepEqual(names(run("t/*.test.mjs")), ["t/a.test.mjs"]);
  assert.deepEqual(names(run("t")), ["t/a.test.mjs", "t/sub/b.spec.ts"]);
  assert.deepEqual(names(run("t/**/*.test.mjs", "t/a.test.mjs")), ["t/a.test.mjs"]);
  assert.deepEqual(names(run("t/helper.mjs")), ["t/helper.mjs"]);
  assert.deepEqual(names(run("./t/**/*.test.mjs")), ["t/a.test.mjs"]);
  assert.deepEqual(names(run("t/@(a|z).test.mjs")), ["t/a.test.mjs"]);
  assert.deepEqual(names(run("t/.cache/*.test.mjs")), ["t/.cache/d.test.mjs"]);
  fs.symlinkSync(path.join(dir, "gone.test.mjs"), path.join(dir, "t", "dangling.test.mjs"));
  assert.deepEqual(names(run("t")), ["t/a.test.mjs", "t/sub/b.spec.ts"]);
  assert.deepEqual(names(run("t/*.test.mjs")), ["t/a.test.mjs"]);
  const none = run("t/*.nothing");
  assert.equal(none.status, 2);
  assert.match(none.stderr, /no files match t\/\*\.nothing/);
});

test("run reports passes, failures and artifacts", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-run-"));
  const file = path.join(dir, "cases.test.mjs");
  fs.writeFileSync(
    file,
    `import { test, expect } from "testingterm";
test("passes", async ({ launch }) => {
  const t = launch("echo ready");
  await expect(t).toHaveText("ready");
});
test("fails", async ({ launch }) => {
  const t = launch("echo something else; sleep 5", { timeout: 200 });
  await expect(t).toHaveText("ready");
});
test.skip("skipped", async () => {});
`,
  );
  const result = spawnSync(process.execPath, [cli, "run", file, "--json", "--out", path.join(dir, "out")], { env, encoding: "utf8" });
  assert.equal(result.status, 1);
  const report = JSON.parse(result.stdout);
  const byName = Object.fromEntries(report.tests.map((t) => [t.name, t]));
  assert.equal(byName.passes.status, "passed");
  assert.equal(byName.fails.status, "failed");
  assert.equal(byName.skipped.status, "skipped");
  assert.match(byName.fails.error, /expected the terminal to show "ready"/);
  assert.ok(byName.fails.artifacts.some((f) => f.endsWith("failure.png")));
});

test("run -e evaluates inline code", () => {
  const output = tt("run", "-e", 'const t = launch("echo inline"); await expect(t).toHaveText("inline"); await t.screenshot();');
  assert.match(output, /1 passed/);
  assert.match(output, /\.png/);
});
