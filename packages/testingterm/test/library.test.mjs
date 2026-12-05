import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import zlib from "node:zlib";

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

function readPng(file) {
  const png = fs.readFileSync(file);
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  assert.equal(png[25], 2, "the test only decodes RGB PNGs");
  const chunks = [];
  for (let at = 8; at < png.length; ) {
    const length = png.readUInt32BE(at);
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") chunks.push(png.subarray(at + 8, at + 8 + length));
    at += length + 12;
  }
  const raw = zlib.inflateSync(Buffer.concat(chunks));
  const stride = width * 3;
  const rgb = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let i = 0; i < stride; i++) {
      const value = raw[y * (stride + 1) + 1 + i];
      const left = i >= 3 ? rgb[y * stride + i - 3] : 0;
      const up = y > 0 ? rgb[(y - 1) * stride + i] : 0;
      const upLeft = y > 0 && i >= 3 ? rgb[(y - 1) * stride + i - 3] : 0;
      const paeth = () => {
        const p = left + up - upLeft;
        const [a, b, c] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - upLeft)];
        return a <= b && a <= c ? left : b <= c ? up : upLeft;
      };
      const predicted = [0, left, up, (left + up) >> 1, filter === 4 ? paeth() : 0][filter];
      rgb[y * stride + i] = (value + predicted) & 255;
    }
  }
  return { width, height, rgb };
}

test("pixels match the screenshot, image and cursor included", async () => {
  const term = launch(["node", path.join(fixtures, "graphics.mjs"), "120"], { artifacts: out, cols: 30, rows: 6 });
  await term.waitForText("done");
  const [r, g, b] = (await term.pixels({ region: { x: 16, y: 50, w: 16, h: 16 } })).at(20, 55);
  assert.deepEqual([r + g, b], [255, 128], "the kitty image is drawn");
  for (const cursor of [true, false]) {
    const shot = readPng((await term.screenshot({ cursor })).path);
    const frame = await term.pixels({ cursor });
    assert.equal(frame.width, shot.width);
    assert.equal(frame.height, shot.height);
    for (let i = 0, j = 0; i < shot.rgb.length; i += 3, j += 4) {
      assert.deepEqual([frame.rgba[j], frame.rgba[j + 1], frame.rgba[j + 2], frame.rgba[j + 3]], [shot.rgb[i], shot.rgb[i + 1], shot.rgb[i + 2], 255], `pixel ${(i / 3) % shot.width},${Math.floor(i / 3 / shot.width)}`);
    }
  }
  await term.close();
});

test("pixels of a region use screenshot coordinates", async () => {
  const term = launch("printf 'label \\033[38;2;10;200;30;48;2;10;200;30mGREEN\\033[0m\\n'", { artifacts: out });
  const box = await term.getByText("GREEN").box();
  const full = await term.pixels();
  const green = await term.pixels({ region: box });
  assert.deepEqual([green.x, green.y, green.width, green.height], [box.x, box.y, box.w, box.h]);
  assert.deepEqual(green.at(box.center.x, box.center.y), [10, 200, 30, 255]);
  assert.deepEqual(green.at(box.x, box.y), full.at(box.x, box.y));
  for (let row = 0; row < box.h; row++) {
    const start = ((box.y + row) * full.width + box.x) * 4;
    assert.deepEqual(green.rgba.subarray(row * box.w * 4, (row + 1) * box.w * 4), full.rgba.subarray(start, start + box.w * 4));
  }
  assert.throws(() => green.at(box.x - 1, box.y), RangeError);
  await assert.rejects(term.pixels({ region: { x: full.width - 4, y: 0, w: 8, h: 8 } }), /not inside/);
  await assert.rejects(term.pixels({ region: { x: 0.5, y: 0, w: 8, h: 8 } }), /whole/);
  await term.close();
});

async function placeholderGrid(mode, cols, rows, options = {}) {
  const term = launch(["node", path.join(fixtures, "placeholders.mjs"), mode], { artifacts: out, cols: 50, rows: 8, cursor: false, ...options });
  await term.waitForText("ready");
  const { cellWidth, cellHeight, padding } = await term.info();
  const grid = await term.pixels({ region: { x: padding, y: padding + cellHeight, w: cols * cellWidth, h: rows * cellHeight } });
  const background = (await term.pixels({ region: { x: 0, y: 0, w: 1, h: 1 } })).at(0, 0).join();
  await term.close();
  const counts = new Map();
  for (let i = 0; i < grid.rgba.length; i += 4) {
    const color = Array.from(grid.rgba.subarray(i, i + 4)).join();
    const key = color === background ? "background" : color;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return { counts, cellWidth, cellHeight };
}

test("kitty unicode placeholder cells draw blank, like real terminals", async () => {
  assert.deepEqual([...(await placeholderGrid("missing", 6, 3)).counts.keys()], ["background"]);
  const { counts } = await placeholderGrid("image", 6, 3);
  assert.deepEqual([...counts.keys()].sort(), ["220,40,40,255", "background"]);
  const unsupported = await placeholderGrid("missing", 6, 3, { capabilities: { kittyGraphics: false } });
  assert.ok(unsupported.counts.size > 1, "without kitty graphics the placeholder is an ordinary unknown character");
});

test("kitty unicode placeholder images keep their aspect ratio", async () => {
  const image = await placeholderGrid("image", 6, 3);
  const box = Math.min(6 * image.cellWidth, 3 * image.cellHeight * 2);
  assert.equal(image.counts.get("220,40,40,255"), (box / 2) * (box / 2));
  const dot = await placeholderGrid("dot", 6, 3);
  const side = Math.min(6 * dot.cellWidth, 3 * dot.cellHeight);
  assert.equal(dot.counts.get("220,40,40,255"), side * side);
  const divider = await placeholderGrid("divider", 8, 1);
  assert.equal(divider.counts.get("220,40,40,255"), 8 * divider.cellWidth * Math.max(1, Math.round((8 * divider.cellWidth) / 96)));
});

test("setTheme reports color scheme changes to programs that subscribed with mode 2031", async () => {
  const term = launch(["node", path.join(fixtures, "scheme.mjs")], { artifacts: out, theme: "dark" });
  await term.waitForText("1: ESC[?997;1n");
  await term.setTheme("light");
  await term.waitForText("2: ESC[?997;2n");
  await term.setTheme({ base: "light", background: "#202020", foreground: "#f0f0f0" });
  await term.waitForText("3: ESC[?997;1n");
  await term.setTheme("Dracula");
  await term.type("s");
  await term.waitForText("4: ESC[?997;1n");
  await term.type("u");
  await term.waitForText("unsubscribed");
  await term.setTheme("light");
  await term.type("s");
  await term.waitForText("5: ESC[?997;2n");
  assert.deepEqual((await term.text()).split("\n"), ["1: ESC[?997;1n", "2: ESC[?997;2n", "3: ESC[?997;1n", "4: ESC[?997;1n", "unsubscribed", "5: ESC[?997;2n"]);
  await term.close();
});

test("the program's OSC 52 copies land on the terminal's own clipboard", async () => {
  const term = launch(["node", path.join(fixtures, "clipboard.mjs")], { artifacts: out });
  await term.waitForText("ready");
  assert.equal(await term.clipboard(), null);
  await term.press("y");
  await expect(term).toHaveClipboard("second line");
  await expect(term).toHaveClipboard(/^second/);
  await expect(term).not.toHaveClipboard("second", { timeout: 100 });
  await term.press("p");
  await term.waitForText("no reply");
  await assert.rejects(expect(term).toHaveClipboard("first line", { timeout: 100 }), /expected the clipboard to be "first line", but it is "second line"/);
  await assert.rejects(expect(term).not.toHaveClipboard(/^second/g, { timeout: 200 }));
  await term.press("c");
  await expect(term).toHaveClipboard("");
  await term.close();
});

test("clipboardRead answers OSC 52 queries with the clipboard", async () => {
  const term = launch(["node", path.join(fixtures, "clipboard.mjs")], { artifacts: out, capabilities: { clipboardRead: true } });
  await term.waitForText("ready");
  await term.setClipboard("pasted from the system");
  await term.press("p");
  await term.waitForText('pasted: "pasted from the system"');
  await term.press("y");
  await term.waitForText("copied");
  await term.press("p");
  await term.waitForText('pasted: "second line"');
  await term.close();

  const noWrites = launch(["node", path.join(fixtures, "clipboard.mjs")], { artifacts: out, capabilities: { preset: "apple-terminal", clipboardRead: true } });
  await noWrites.waitForText("ready");
  await noWrites.setClipboard("reads work without writes");
  await noWrites.press("p");
  await noWrites.waitForText('pasted: "reads work without writes"');
  await noWrites.press("y");
  await noWrites.waitForText("copied");
  assert.equal(await noWrites.clipboard(), "reads work without writes");
  await noWrites.close();
});

test("toHaveColorAt waits for a pixel color", async () => {
  const term = launch(["node", path.join(fixtures, "square.mjs")], { artifacts: out, cursor: false });
  const point = { x: 30, y: 30 };
  await expect(term).toHaveColorAt(point, "#dc1e1e");
  await term.press("g");
  const started = Date.now();
  await expect(term).toHaveColorAt(point, "#1ec81e");
  assert.ok(Date.now() - started >= 250, "it waited for the redraw");
  await expect(term).not.toHaveColorAt(point, "#dc1e1e");
  await expect(term).toHaveColorAt({ col: 0, row: 0 }, "#1EC81E");
  await expect(term).toHaveColorAt(point, "#20c420", { tolerance: 4 });
  await assert.rejects(expect(term).toHaveColorAt(point, "#20c420", { timeout: 100 }), /expected the pixel at 30,30 to be #20c420 within 100ms, but it is #1ec81e/);
  await assert.rejects(expect(term).toHaveColorAt(point, "green"), TypeError);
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
