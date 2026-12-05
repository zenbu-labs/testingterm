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

test("waitForStable waits for kitty graphics to stop changing", async () => {
  const term = launch(["node", path.join(fixtures, "graphics.mjs"), "1500"], { artifacts: out });
  await term.waitForText("go");
  await term.waitForStable(500);
  assert.ok((await term.text()).includes("done"));
  await term.close();
});

test("waitForStable waits for unicode placeholder images to stop changing", async () => {
  const term = launch(["node", path.join(fixtures, "graphics.mjs"), "1500", "placeholder"], { artifacts: out });
  await term.waitForText("go");
  await term.waitForStable(500);
  assert.ok((await term.text()).includes("done"));
  await term.close();
});

test("waitForStable ignores redraws of the same image", async () => {
  const term = launch(["node", path.join(fixtures, "graphics.mjs"), "3000", "same"], { artifacts: out });
  await term.waitForText("go");
  await term.waitForStable(300);
  assert.ok(!(await term.text()).includes("done"));
  await term.close();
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

test("theme: ghostty follows the Ghostty config, includes and theme files", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ghostty-config-"));
  fs.mkdirSync(path.join(dir, "themes"));
  fs.writeFileSync(path.join(dir, "config"), "config-file = ?extra/theme.ghostty\nfont-size = 15\npalette = 2=#00ff88\n");
  fs.mkdirSync(path.join(dir, "extra"));
  fs.writeFileSync(path.join(dir, "extra", "theme.ghostty"), "theme = light:Mine,dark:Dracula\n");
  fs.writeFileSync(path.join(dir, "themes", "Mine"), "background = #101010\nforeground = #eeeeee\npalette = 1=#abcdef\n");
  process.env.TESTINGTERM_GHOSTTY_CONFIG_DIRS = dir;
  try {
    const colors = "printf '\\033[31mred\\033[32mgreen\\033[0m\\n'; sleep 5";
    const light = launch(colors, { artifacts: out, theme: "ghostty:light" });
    await expect(light).toHaveText("redgreen");
    const [red, green] = (await light.styles())[0];
    assert.deepEqual([red.fg, green.fg], ["#abcdef", "#00ff88"]);
    assert.equal((await light.info()).cellHeight > 0, true);
    await light.close();
    const dark = launch(colors, { artifacts: out, theme: "ghostty:dark" });
    await expect(dark).toHaveText("redgreen");
    assert.equal((await dark.styles())[0][0].fg, "#ff5555");
    await dark.close();
  } finally {
    delete process.env.TESTINGTERM_GHOSTTY_CONFIG_DIRS;
  }
});

test("rex themes resolve by name and id", async () => {
  const term = launch("printf '\\033[31mred\\033[0m\\n'; sleep 5", { artifacts: out, theme: "merino-dark" });
  await expect(term).toHaveText("red");
  assert.equal((await term.styles())[0][0].fg, "#ff7b72");
  await term.setTheme("rex:Alpine Milk");
  await term.close();
});

const node = (code) => [process.execPath, "-e", code];

test("capabilities: disabled features are ignored and reported as unsupported", async () => {
  const term = launch(menu, { artifacts: out, capabilities: { mouse: false, alternateScreen: false } });
  await expect(term).toHaveText("demo menu");
  const screen = await term.screen();
  assert.equal(screen.mouseTracking, false);
  assert.equal(screen.altScreen, false);
  assert.equal((await term.click({ col: 5, row: 3 })).sent, false);
  await term.press("Down");
  await expect(term).toHaveText("selected: Run tests");
  await term.close();

  const probe = node(`process.stdin.setRawMode(true); process.stdout.write("\\x1b[?2004$p\\x1b[?u\\x1b[c"); let got = ""; process.stdin.on("data", d => { got += d; if (got.includes("c")) { console.log(JSON.stringify(got)); process.exit(0); } });`);
  const basic = launch(probe, { artifacts: out, capabilities: "basic" });
  await basic.waitForExit();
  const reply = await basic.text();
  assert.match(reply, /\?2004;0\$y/);
  assert.doesNotMatch(reply, /\?\d+u/);
  await basic.close();
});

test("capabilities: color depth and TERM", async () => {
  const sgr = "printf '\\033[38;2;250;10;10mX\\033[1;38;5;208mY\\033[0m %s %s\\n' \"$TERM\" \"${COLORTERM:-none}\"; sleep 5";
  const c256 = launch(sgr, { artifacts: out, capabilities: { colors: 256 } });
  await expect(c256).toHaveText("xterm-256color none");
  assert.equal((await c256.styles())[0][0].fg, "#ff0000");
  await c256.close();
  const c16 = launch(sgr, { artifacts: out, capabilities: { colors: 16 } });
  await expect(c16).toHaveText("xterm none");
  const [x, y] = (await c16.styles())[0];
  assert.ok(x.fg && y.fg && y.bold);
  await c16.close();
  const dumb = launch(sgr, { artifacts: out, capabilities: "dumb" });
  await expect(dumb).toHaveText("dumb none");
  const spans = (await dumb.styles())[0];
  assert.equal(spans[0].fg, undefined);
  assert.equal(spans.find((s) => s.text.startsWith("Y"))?.bold, true);
  await dumb.close();
  const full = launch(sgr, { artifacts: out });
  await expect(full).toHaveText("xterm-256color truecolor");
  assert.equal((await full.styles())[0][0].fg, "#fa0a0a");
  await full.close();
});
