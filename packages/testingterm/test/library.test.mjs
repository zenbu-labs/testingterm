import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

import { expect, launch } from "../dist/index.js";

const fixtures = path.join(import.meta.dirname, "fixtures");
const menu = ["node", path.join(fixtures, "menu.mjs")];
const out = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-test-"));

test("reads text and styles", async () => {
  const term = launch("printf '\\033[1;32mgreen\\033[0m plain\\n'", { artifacts: out });
  await expect(term).toHaveText("green plain");
  const styles = await term.styles();
  assert.deepEqual(styles[0][0], { text: "green", col: 0, fg: "#6bc46d", bold: true });
  await term.close();
});

test("waits for exit and reports the code", async () => {
  const term = launch("exit 3", { artifacts: out });
  assert.deepEqual(await term.waitForExit(), { exitCode: 3, signal: null });
  await term.close();
});

test("fails a wait with the screen attached", async () => {
  const term = launch("echo nope; sleep 5", { artifacts: out, timeout: 200 });
  await assert.rejects(term.waitForText("never"), (error) => error.message.includes("timed out") && error.screen.includes("nope"));
  await term.close();
});

test("drives a TUI with keys and a click", async () => {
  const term = launch(menu, { artifacts: out });
  await expect(term).toHaveText("demo menu");
  await expect(term).toHaveTitle("demo menu");
  const screen = await term.screen();
  assert.equal(screen.altScreen, true);
  assert.equal(screen.mouseTracking, true);
  await term.press(["Down", "Down", "Enter"]);
  await expect(term).toHaveText("You picked Deploy");
  await term.getByText("Run tests").click();
  await expect(term).toHaveText("You picked Run tests");
  await term.press("j", { count: 2 });
  await expect(term).toHaveText("selected: Quit");
  await term.press("Enter");
  await expect(term).toHaveExited({ code: 0 });
  await term.close();
});

test("locators are strict", async () => {
  const term = launch("echo 'one two one'", { artifacts: out });
  await expect(term).toHaveText("two");
  await assert.rejects(term.getByText("one").box(), /matched 2 places/);
  const second = await term.getByText("one").nth(1).box();
  assert.equal(second.col, 8);
  await expect(term.getByText("one")).toHaveCount(2);
  await term.close();
});

test("types into a program and handles ctrl+c", async () => {
  const term = launch("cat", { artifacts: out });
  await term.type("hello\n");
  await expect(term).toHaveText(/hello\nhello/);
  await term.press("ctrl+c");
  const status = await term.waitForExit();
  assert.ok(status.exitCode !== 0 || status.signal);
  await term.close();
});

test("resizes and the program sees it", async () => {
  const term = launch(["sh", "-c", "trap 'stty size' WINCH; stty size; while :; do sleep 0.05; done"], { artifacts: out, cols: 80, rows: 24 });
  await expect(term).toHaveText("24 80");
  await term.resize(120, 40);
  await expect(term).toHaveText("40 120");
  await term.close();
});

test("screenshot, video and profile files", async () => {
  const term = launch(menu, { artifacts: out, record: true, profile: true });
  await expect(term).toHaveText("demo menu");
  const shot = await term.screenshot();
  assert.ok(fs.statSync(shot.path).size > 1000);
  assert.deepEqual([shot.width % 2, shot.height % 2], [0, 0]);
  await term.press("Down");
  await term.waitForStable(100);
  const { video, profile } = await term.close();
  assert.ok(video && fs.statSync(video).size > 1000);
  const trace = JSON.parse(fs.readFileSync(profile, "utf8"));
  assert.ok(trace.traceEvents.some((e) => e.name === "press"));
  assert.ok(trace.traceEvents.some((e) => e.name === "output"));
});

test("scrollback keeps lines that scrolled away", async () => {
  const term = launch("seq 1 200", { artifacts: out, rows: 10 });
  await term.waitForExit();
  const text = await term.scrollback();
  assert.ok(text.startsWith("1\n2\n3"));
  assert.ok(text.includes("200"));
  assert.ok(!(await term.text()).includes("\n1\n"));
  await term.close();
});

test("isolate gives the program an empty home", async () => {
  const term = launch("echo HOME=$HOME; ls -A $HOME | wc -l", { artifacts: out, isolate: true });
  await term.waitForExit();
  const text = await term.text();
  assert.ok(!text.includes(`HOME=${os.homedir()}\n`));
  assert.match(text, /^\s*0$/m);
  await term.close();
});

test("themes by name, custom colors, and switching live", async () => {
  const red = "printf '\\033[31mred\\033[0m\\n'; sleep 5";
  const term = launch(red, { artifacts: out, theme: "Dracula" });
  await expect(term).toHaveText("red");
  assert.equal((await term.styles())[0][0].fg, "#ff5555");
  await term.setTheme("catppuccin mocha");
  assert.equal((await term.styles())[0][0].fg, "#f38ba8");
  await term.setTheme({ base: "Dracula", palette: { 1: "#123456" } });
  assert.equal((await term.styles())[0][0].fg, "#123456");
  await assert.rejects(term.setTheme("draculaa"), /did you mean "Dracula"/);
  await term.close();
});

test("an unknown theme at launch fails clearly", async () => {
  const term = launch("echo hi", { artifacts: out, theme: "not a real theme at all" });
  await assert.rejects(term.waitForText("hi"), /unknown theme/);
});
