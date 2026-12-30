import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import zlib from "node:zlib";

import { expect, launch } from "../dist/index.js";
import { mp4 } from "./mp4.mjs";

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

test("a missing program says command not found and exits with 127", async () => {
  for (const program of ["no-such-program", "/no/such/program"]) {
    const term = launch([program], { artifacts: out });
    assert.equal((await term.waitForExit()).exitCode, 127);
    assert.equal((await term.text()).trim(), `${program}: command not found`);
    await term.close();
  }
});

test("a program behind something that is not a folder shows the real error, not command not found", async () => {
  const file = path.join(out, "not-a-folder");
  fs.writeFileSync(file, "");
  const term = launch([path.join(file, "tool")], { artifacts: out });
  await assert.rejects(term.waitForExit(), (error) => error.message.includes("could not start") && error.message.includes("Not a directory"));
  await term.close().catch(() => {});
});

test("a script whose interpreter is missing names it and exits with 127", async () => {
  const dir = path.join(out, "broken-scripts");
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, "broken-tool"), "#!/no/such/interpreter -x\n", { mode: 0o755 });
  fs.writeFileSync(path.join(dir, "windows.sh"), "#!/bin/sh\r\necho hi\r\n", { mode: 0o755 });
  for (const [program, interpreter] of [
    [path.join(dir, "broken-tool"), "/no/such/interpreter"],
    ["broken-tool", "/no/such/interpreter"],
    ["./windows.sh", "/bin/sh\\r"],
  ]) {
    const term = launch([program], { artifacts: out, cols: 300, cwd: dir, env: { PATH: `${dir}:${process.env.PATH}` } });
    assert.deepEqual(await term.waitForExit(), { exitCode: 127, signal: null });
    assert.equal((await term.text()).trim(), `could not start ${program}: its interpreter ${interpreter} does not exist`);
    await term.close();
  }
});

test("a named pipe as the program fails instead of hanging", async () => {
  const pipe = path.join(out, "pipe");
  execFileSync("mkfifo", ["-m", "755", pipe]);
  const term = launch([pipe], { artifacts: out });
  await assert.rejects(term.waitForExit(), (error) => error.message.includes(`could not start ${pipe}: Permission denied`));
  await term.close().catch(() => {});
});

test("a program starts with no files open but its terminal", async () => {
  const term = launch(["/bin/sh", "-c", "for fd in /dev/fd/*; do echo \"open ${fd##*/}\"; done; echo done"], { artifacts: out });
  await expect(term).toHaveText("done");
  const open = [...(await term.text()).matchAll(/open (\d+)/g)].map((match) => Number(match[1]));
  assert.deepEqual(open.filter((fd) => fd <= 2), [0, 1, 2]);
  assert.ok(open.length <= 4, `only the folder being listed may be open too: ${open}`);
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

test("a locator or assertion waiting on a program that exits fails at once instead of at the timeout", async () => {
  const term = launch("echo bye", { artifacts: out, timeout: 5000 });
  const started = performance.now();
  await assert.rejects(term.getByText("never").box(), /getByText\("never"\) did not appear before the program exited/);
  await assert.rejects(expect(term).toHaveScreen("never"));
  await assert.rejects(expect(term.getByText("bye")).not.toBeVisible(), /not to be visible before the program exited/);
  await assert.rejects(expect(term.getByText(/bye/)).toHaveCount(0), /to match 0 places before the program exited/);
  await assert.rejects(expect(term).toHaveText("never"), /to show "never" before the program exited/);
  await assert.rejects(expect(term.getByText("program exited")).toBeVisible({ timeout: 50 }), /to be visible before the program exited/);
  assert.ok(performance.now() - started < 2000);
  await term.close();
});

test("exact locators match whole words, next to wide characters too", async () => {
  const term = launch("echo '名前one one 名前 phone one'", { artifacts: out });
  await expect(term).toHaveText("phone");
  assert.deepEqual((await term.getByText("one", { exact: true }).all()).map((box) => box.col), [8, 23]);
  assert.deepEqual((await term.getByText("名前", { exact: true }).all()).map((box) => box.col), [12]);
  await expect(term.getByText("one")).toHaveCount(4);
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

test("keyDown and keyUp: a program that quits while the key is held leaves the release to the shell only if it left kitty key events on", async () => {
  for (const [mode, lands] of [["untidy", "^[[99;5:3u^[[57442;1:3u"], ["tidy", "typed"]]) {
    const app = `node ${JSON.stringify(path.join(fixtures, "quits-held.mjs"))} ${mode}`;
    const term = launch(["sh", "-c", `${app}; stty echo; echo shell; exec cat`], { artifacts: out, cols: 60, rows: 8 });
    await expect(term).toHaveText("app running");
    await term.keyDown("ctrl+c");
    await expect(term).toHaveText("shell");
    await term.keyUp("ctrl+c");
    if (mode === "tidy") await term.type("typed");
    await expect(term).toHaveText(`shell\n${lands}`);
    await assert.rejects(term.keyUp("ctrl+c"), /"ctrl" is not held down/);
    await term.close();
  }
});

test("setOutputDelay: a key released before the terminal applies the program's last output still sends its release", async () => {
  for (const [delay, lands] of [[1500, "^[[99;5:3u^[[57442;1:3u"], [0, "typed"]]) {
    const app = `node ${JSON.stringify(path.join(fixtures, "quits-held.mjs"))} tidy`;
    const term = launch(["sh", "-c", `${app}; stty echo; echo shell; exec cat`], { artifacts: out, cols: 60, rows: 8 });
    await expect(term).toHaveText("app running");
    await term.setOutputDelay(delay);
    await term.keyDown("ctrl+c");
    while ((await term.processes()).some((p) => p.name.includes("node"))) await new Promise((resolve) => setTimeout(resolve, 10));
    await new Promise((resolve) => setTimeout(resolve, 200));
    if (delay) assert.doesNotMatch(await term.text(), /app quit/);
    await term.keyUp("ctrl+c");
    if (!delay) await term.type("typed");
    await expect(term).toHaveText(`shell\n${lands}`);
    await term.close();
  }
});

test("outputDelay: late query replies and a complete screen at exit", async () => {
  const query = `process.stdin.setRawMode(true); const at = Date.now(); process.stdout.write("\\x1b[c"); process.stdin.once("data", () => { process.stdout.write("answered " + (Date.now() - at >= 290 ? "late" : "early")); process.exit(0); });`;
  const term = launch(["node", "-e", query], { artifacts: out, cols: 60, rows: 8, outputDelay: 300 });
  await term.waitForExit();
  assert.match(await term.text(), /answered late/);
  const leaves = `process.stdin.setRawMode(true); process.stdout.write("bye\\x1b[c"); setTimeout(() => { process.stdin.setRawMode(false); process.exit(0); }, 60);`;
  const gone = launch(["node", "-e", leaves], { artifacts: out, cols: 60, rows: 8, outputDelay: 5000 });
  await gone.waitForExit();
  assert.equal(await gone.text(), "bye", "a reply to a program that has exited is not echoed onto the screen");
  await gone.close();
  await assert.rejects(term.setOutputDelay(-1), /output delay must be from 0 to 600000/);
  await term.close();
});

test("regexes match the screen as they match its text in JavaScript, and an error that isn't a missed wait is passed on", async () => {
  const term = launch(["sh", "-c", "printf ' alpha bravo\\n echo\\n india\\n'; exec cat"], { artifacts: out, cols: 40, rows: 6 });
  await term.waitForText("india");
  const { text } = await term.screen();
  for (const re of [/^.*alpha/m, /alpha(?! india)/, /^(?!zzz).*alpha/m, /^(?=.*alpha).*bravo/m, /(?<=alpha )bravo/, /(\w)\w+\1(?!\w)/, /ALPHA/i, /bravo\n echo/, /\p{L}+$/u, /alpha.*india/s, /[\w--a]cho/v]) {
    assert.match(text, re);
    assert.equal(await term.waitForText(re, { timeout: 300 }), re.exec(text)[0], String(re));
    await expect(term).toHaveText(re, { timeout: 300 });
  }
  await expect(term.getByText(/a\w+(?= bravo)/)).toBeVisible();
  await expect(term.getByText(/bravo$/)).toBeVisible();
  const started = performance.now();
  await assert.rejects(expect(term).toHaveText(/alpha(?! bravo)/, { timeout: 300 }), /expected the terminal to show .* within 300ms/);
  assert.ok(performance.now() - started >= 290, "a regex that doesn't match waits for the whole timeout");
  await term.close();
  await assert.rejects(expect(term).toHaveText("nowhere", { timeout: 300 }), (error) => !/expected the terminal to show/.test(error.message));
});

test("regexes on a prompt that ends in a space, wide text, and the g and y flags", async () => {
  const term = launch(["sh", "-c", "printf '\u{1f680} Caf\u00e9 \u65e5\u672c 42\\nName: '; exec cat"], { artifacts: out, cols: 40, rows: 6 });
  await expect(term.getByText(/Name: /)).toBeVisible();
  await expect(term.getByText(/Name: $/)).toBeVisible();
  await expect(term.getByText(/42$/)).toBeVisible();
  for (const text of ["\u{1f680}", "\u65e5\u672c", "42", "Name"]) {
    assert.deepEqual(await term.find(new RegExp(text)), await term.find(text), text);
  }
  assert.equal((await term.find(/^../))[0].text, "\u{1f680}", "without u, an emoji is two characters, as in JavaScript");
  assert.equal((await term.find(/^../u))[0].text, "\u{1f680} ");
  assert.equal(await term.getByText(/a/g).count(), 2);
  await assert.rejects(expect(term).toHaveText(/Name/y, { timeout: 100 }), /expected the terminal to show/);
  await expect(term).not.toHaveText(/Name/y, { timeout: 100 });
  await term.close();
});

test("a regex sees screens that are shown for a moment, and a slow one doesn't hold up the terminal", async () => {
  const frames = Array.from({ length: 30 }, (_, i) => `\x1b[?2026h\x1b[Hframe ${String(i).padStart(2, "0")}\x1b[?2026l`).join("");
  const term = launch(["node", "-e", `process.stdin.once("data", () => { process.stdout.write(${JSON.stringify(frames)}); setInterval(() => {}, 1000); }); process.stdin.setRawMode(true); process.stdout.write("ready\\r\\n\\r\\n" + "a".repeat(22) + "!")`], { artifacts: out, cols: 40, rows: 6 });
  await term.waitForText("ready");
  const brief = [term.waitForText(/frame 0[37]/), term.waitForText(/frame 1(?=2)/)];
  await term.press("x");
  assert.deepEqual(await Promise.all(brief), ["frame 03", "frame 1"]);
  await assert.rejects(term.waitForText(/(a+)+$/, { timeout: 100 }), /timed out after \d+ms waiting for \/\(a\+\)\+\$\//);
  const started = performance.now();
  await term.waitForText("frame 29");
  assert.ok(performance.now() - started < 1000, "the engine was never busy matching");
  await term.close();
});

test("compose: drawn at the cursor and never in text(), keys during it send nothing, type() commits, compose(\"\") ends it", async () => {
  const term = launch(["node", path.join(fixtures, "prompt.mjs")], { artifacts: out, cols: 40, rows: 8 });
  await expect(term).toHaveText("Enter sends");
  await term.type("hi ");
  await expect(term).toHaveText("> hi");
  const plain = await term.pixels();
  await term.compose("にほんご");
  let screen = await term.screen();
  assert.deepEqual(screen.composition, { col: 5, row: 1, text: "にほんご", width: 8 });
  assert.equal(screen.text, "Enter sends the message\n> hi");
  assert.equal(await term.getByText("にほんご").count(), 0);
  assert.ok(!Buffer.from((await term.pixels()).rgba).equals(Buffer.from(plain.rgba)), "the composition is drawn");
  await term.press("Enter");
  await term.type("日本語");
  await term.press("Enter");
  await expect(term).toHaveText("sent: hi 日本語");
  assert.doesNotMatch(await term.text(), /sent: hi\n/, "Enter during the composition sent nothing");
  assert.equal((await term.screen()).composition, null, "type() committed");
  await term.compose("か");
  assert.deepEqual((await term.screen()).composition, { col: 2, row: 3, text: "か", width: 2 }, "it follows the cursor");
  await term.compose("");
  await term.type("x\n");
  await expect(term).toHaveText("sent: x");
  assert.doesNotMatch(await term.text(), /か/);
  await term.close();
});

test("resizes and the program sees it", async () => {
  const term = launch(["sh", "-c", "trap 'stty size' WINCH; stty size; while :; do sleep 0.05; done"], { artifacts: out, cols: 80, rows: 24 });
  await expect(term).toHaveText("24 80");
  await term.resize(120, 40);
  await expect(term).toHaveText("40 120");
  await term.close();
});

const visibility = (...args) => ["node", path.join(fixtures, "visibility.mjs"), ...args];

test("setVisible(false) and (true) send hidden then visible reports, once per change", async () => {
  const term = launch(visibility(), { artifacts: out, cols: 40, rows: 10 });
  await expect(term).toHaveText("1: visible");
  assert.equal((await term.screen()).visibilityReports, true);
  assert.equal((await term.info()).visible, true);
  await term.setVisible(false);
  await expect(term).toHaveText("2: HIDDEN");
  await term.setVisible(false);
  assert.equal((await term.info()).visible, false);
  await term.type("q");
  await expect(term).toHaveText("3: HIDDEN");
  await term.setVisible(true);
  await expect(term).toHaveText("4: visible");
  await term.type("q");
  await expect(term).toHaveText("5: visible");
  assert.doesNotMatch(await term.text(), /6:/);
  await assert.rejects(term.setVisible("no"), /true or false/);
  await term.close();
});

test("launch({ visible: false }) starts hidden and a program without mode 2033 gets no reports", async () => {
  const hidden = launch(visibility(), { artifacts: out, cols: 40, rows: 10, visible: false });
  await expect(hidden).toHaveText("1: HIDDEN");
  assert.equal((await hidden.info()).visible, false);
  await hidden.setVisible(true);
  await expect(hidden).toHaveText("2: visible");
  await hidden.close();

  const off = launch(visibility("--off"), { artifacts: out, cols: 40, rows: 10 });
  await expect(off).toHaveText("ready");
  assert.equal((await off.screen()).visibilityReports, false);
  await off.setVisible(false);
  await off.setVisible(true);
  await off.type("x");
  await expect(off).toHaveText("other: x");
  assert.doesNotMatch(await off.text(), /\d: /);
  await off.type("q");
  await expect(off).toHaveText("1: visible");
  await off.close();
});

test("setFontSize zooms like cmd+minus: same window, smaller cells, more cols and rows", async () => {
  const report = async (n) => {
    await term.waitForText(`#${n} `);
    const [, cols, rows, cellWidth, cellHeight, width, height] = (await term.text()).replace(/\n/g, "").match(/grid (\d+)x(\d+) cell (\d+)x(\d+) text (\d+)x(\d+)/).map(Number);
    return { cols, rows, cellWidth, cellHeight, width, height };
  };
  const term = launch(["node", path.join(fixtures, "zoom.mjs")], { artifacts: out, cols: 80, rows: 12, record: true });
  const before = await report(1);
  const info = await term.info();
  const shot = await term.screenshot();
  assert.deepEqual([before.cols, before.rows, before.cellWidth, before.cellHeight], [80, 12, info.cellWidth, info.cellHeight]);

  const zoomed = await term.setFontSize(9);
  assert.ok(zoomed.cols > 80 && zoomed.rows > 12, JSON.stringify(zoomed));
  assert.ok(zoomed.cellWidth < before.cellWidth && zoomed.cellHeight < before.cellHeight, JSON.stringify(zoomed));
  const seen = await report(2);
  assert.deepEqual([seen.cols, seen.rows, seen.cellWidth, seen.cellHeight], [zoomed.cols, zoomed.rows, zoomed.cellWidth, zoomed.cellHeight]);
  assert.ok(before.width - seen.width >= 0 && before.width - seen.width < zoomed.cellWidth, `${seen.width} vs ${before.width}`);
  assert.ok(before.height - seen.height >= 0 && before.height - seen.height < zoomed.cellHeight, `${seen.height} vs ${before.height}`);

  const after = await term.info();
  assert.deepEqual([after.width, after.height, after.cols, after.rows, after.fontSize], [info.width, info.height, zoomed.cols, zoomed.rows, 9]);
  const zoomedShot = await term.screenshot();
  assert.deepEqual([zoomedShot.width, zoomedShot.height], [shot.width, shot.height]);
  const [match] = await term.find("#2");
  assert.deepEqual([match.x, match.y, match.h], [after.padding, after.padding, zoomed.cellHeight]);

  await assert.rejects(term.setFontSize(3), /4 to 96/);
  await assert.rejects(term.setFontSize(200), /4 to 96/);
  await assert.rejects(term.setFontSize(NaN), /finite number/);
  assert.deepEqual(await term.setFontSize(13), { cols: 80, rows: 12, cellWidth: before.cellWidth, cellHeight: before.cellHeight });
  await report(3);
  const { video } = await term.close();
  assert.ok(video && fs.statSync(video).size > 1000);

  await assert.rejects(launch("true", { artifacts: out, fontSize: 200 }).waitForText("never"), /4 to 96/);
});

test("an engine that fails at startup rejects with its own error even when its stderr is read after its exit", async () => {
  const engine = process.env.TESTINGTERM_ENGINE ?? path.join(import.meta.dirname, "..", "..", "..", "engine", "target", "release", "testingterm-engine");
  const saved = process.env.TESTINGTERM_ENGINE;
  process.env.TESTINGTERM_ENGINE = path.join(fixtures, "slow-stderr.sh");
  process.env.SLOW_STDERR_ENGINE = engine;
  let term;
  try {
    term = launch("true", { artifacts: out, fontSize: 200 });
  } finally {
    if (saved === undefined) delete process.env.TESTINGTERM_ENGINE;
    else process.env.TESTINGTERM_ENGINE = saved;
    delete process.env.SLOW_STDERR_ENGINE;
  }
  await assert.rejects(term.waitForText("never"), { name: "EngineError", message: "the terminal stopped: testingterm-engine: font size must be a number of points from 4 to 96, got 200" });
  await assert.rejects(term.screen(), /font size must be/);
});

test("a zoom that keeps the grid still reaches the program with the new cell size", async () => {
  const term = launch(["node", path.join(fixtures, "zoom.mjs")], { artifacts: out, cols: 14, rows: 3 });
  await term.waitForText("#1 ");
  const before = await term.info();
  const zoomed = await term.setFontSize(12.7);
  assert.deepEqual([zoomed.cols, zoomed.rows], [14, 3]);
  assert.notDeepEqual([zoomed.cellWidth, zoomed.cellHeight], [before.cellWidth, before.cellHeight]);
  await term.waitForText("#2 ");
  assert.match((await term.text()).replace(/\n/g, ""), new RegExp(`grid 14x3 cell ${zoomed.cellWidth}x${zoomed.cellHeight} `));
  assert.equal((await term.info()).fontSize, 12.7);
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
  assert.ok(trace.traceEvents.some((e) => e.name === "program" && e.args.cpu_percent >= 0 && e.args.rss_mb > 0));
  assert.ok(trace.metadata.summary.program.max_rss_mb > 0);
  // Every frame in the video was rendered and timed, the last one rendered on close included.
  const renders = trace.traceEvents.filter((e) => e.name === "video frame").length;
  assert.ok(renders >= mp4(video).samples, `${renders} renders for ${mp4(video).samples} frames`);
});

const ticker = ["node", path.join(fixtures, "ticker.mjs")];
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

test("a clip records next to the video from launch, and stopRecording() never stops that video", async () => {
  const term = launch(ticker, { artifacts: out, cols: 20, rows: 3, record: true, profile: true });
  await term.waitForText("tick");
  const [video] = (await term.info()).recordings;
  const clip = path.join(out, "clip-60.mp4");
  const clipStart = performance.now();
  assert.deepEqual(await term.startRecording({ path: clip, fps: 60 }), { path: clip });
  assert.deepEqual((await term.info()).recordings, [video, clip]);
  await assert.rejects(term.startRecording({ path: clip }), /already recording to .*clip-60\.mp4/);
  await assert.rejects(term.startRecording({ path: video }), /already recording to/);
  const linked = path.join(out, "linked");
  fs.symlinkSync(out, linked);
  await assert.rejects(term.startRecording({ path: path.join(linked, "clip-60.mp4") }), /already recording to .*linked\/clip-60\.mp4/);
  await pause(1000);
  const stopped = await term.stopRecording();
  const clipWall = performance.now() - clipStart;
  assert.equal(stopped.path, clip);
  assert.deepEqual((await term.info()).recordings, [video]);
  await assert.rejects(term.stopRecording(), /no recording to stop: the video recorded from launch stops when the terminal closes/);
  await assert.rejects(term.stopRecording(video), /is the video recorded from launch; it stops when the terminal closes/);
  await assert.rejects(term.stopRecording(clip), /not recording to .*clip-60\.mp4/);
  await pause(300);
  const closed = await term.close();
  assert.equal(closed.video, video);
  const clipFile = mp4(clip);
  const videoFile = mp4(video);
  assert.equal(clipFile.timescale, 60);
  assert.equal(videoFile.timescale, 30);
  assert.ok(Math.abs(clipFile.durationMs - stopped.durationMs) < 1000 / 60, `clip ${clipFile.durationMs}ms, stopRecording said ${stopped.durationMs}ms`);
  assert.ok(clipFile.durationMs > 900 && clipFile.durationMs <= clipWall + 3000 / 60, `clip ${clipFile.durationMs}ms, recorded for ${clipWall}ms`);
  assert.ok(clipFile.samples >= 20, `${clipFile.samples} clip frames`);
  assert.ok(videoFile.durationMs > clipFile.durationMs + 250, `video ${videoFile.durationMs}ms, clip ${clipFile.durationMs}ms`);
  // Every 30fps slot is also a 60fps slot, so while both record each video frame comes from a render the clip needed anyway.
  const trace = JSON.parse(fs.readFileSync(closed.profile, "utf8"));
  const renders = trace.traceEvents.filter((e) => e.name === "video frame").length;
  assert.ok(trace.traceEvents.some((e) => e.name === "video frame" && e.ph === "X" && e.dur > 0), "no render times");
  assert.ok(renders < clipFile.samples + videoFile.samples * 0.75, `${renders} renders for ${clipFile.samples} + ${videoFile.samples} frames`);
});

test("overlapping recordings with different fps each keep their own frame rate", async () => {
  const term = launch(ticker, { artifacts: out, cols: 20, rows: 3 });
  await term.waitForText("tick");
  const fast = path.join(out, "overlap-60.mp4");
  const slow = path.join(out, "overlap-24.mp4");
  const started = performance.now();
  await term.startRecording({ path: fast, fps: 60 });
  await term.startRecording({ path: slow, fps: 24 });
  await pause(700);
  const first = { ...(await term.stopRecording(fast)), wall: performance.now() - started };
  await pause(500);
  const second = { ...(await term.stopRecording()), wall: performance.now() - started };
  assert.deepEqual([first.path, second.path], [fast, slow]);
  await assert.rejects(term.stopRecording(), /^EngineError: not recording$/);
  await term.close();
  for (const [file, fps, { durationMs, wall }] of [[fast, 60, first], [slow, 24, second]]) {
    const video = mp4(file);
    assert.equal(video.timescale, fps);
    assert.ok(Math.abs(video.durationMs - durationMs) < 1000 / fps, `${fps}fps: ${video.durationMs}ms, stopRecording said ${durationMs}ms`);
    assert.ok(video.durationMs <= wall + 3000 / fps, `${fps}fps: ${video.durationMs}ms long, recorded for ${wall}ms`);
    assert.ok(video.samples >= (video.durationMs * fps) / 3000, `${fps}fps: ${video.samples} frames in ${video.durationMs}ms`);
  }
});

test("close finishes recordings that are still running", async () => {
  const term = launch(ticker, { artifacts: out, cols: 20, rows: 3 });
  await term.waitForText("tick");
  const clips = (await Promise.all([term.startRecording(), term.startRecording({ fps: 60 })])).map((clip) => clip.path);
  assert.notEqual(clips[0], clips[1]);
  await pause(200);
  assert.deepEqual(await term.close(), { video: undefined, profile: undefined });
  for (const clip of clips) assert.ok(mp4(clip).samples > 0);
});

test("input reaches the program as fast while a recording's encoder can't keep up", async () => {
  // Every frame redraws a large screen with new characters, which takes the H.264 encoder far longer than a frame slot.
  const wheel = async (recording) => {
    const term = launch(["node", path.join(fixtures, "redraw.mjs")], { artifacts: out, cols: 160, rows: 48 });
    await term.waitForText("!");
    const clip = recording ? (await term.startRecording({ fps: 60 })).path : undefined;
    await pause(500);
    const times = [];
    for (let i = 0; i < 20; i++) {
      const start = performance.now();
      await term.wheel(i % 2 ? 1 : -1, { col: 5, row: 5 });
      times.push(performance.now() - start);
    }
    times.sort((a, b) => a - b);
    const stopped = clip && (await term.stopRecording(clip));
    await term.close();
    return { p90: times[17], max: times[19], stopped };
  };
  const off = await wheel(false);
  const on = await wheel(true);
  assert.ok(on.p90 < off.p90 + 20, `wheel p90 ${on.p90.toFixed(1)}ms recording, ${off.p90.toFixed(1)}ms not`);
  assert.ok(on.max < off.max + 100, `wheel max ${on.max.toFixed(1)}ms recording, ${off.max.toFixed(1)}ms not`);
  assert.ok(on.stopped.droppedFrames > 0, JSON.stringify(on.stopped));
  const clip = mp4(on.stopped.path);
  assert.ok(clip.samples > 0);
  assert.ok(Math.abs(clip.durationMs - on.stopped.durationMs) < 1000 / 60, `clip ${clip.durationMs}ms, stopRecording said ${on.stopped.durationMs}ms`);
});

test("processes() lists the program and its children until it exits, and info().programPid turns null", async () => {
  const term = launch(["node", path.join(fixtures, "tree.mjs")], { artifacts: out });
  const child = Number((await term.waitForText(/child \d+/)).split(" ")[1]);
  const info = await term.info();
  assert.equal(typeof info.programPid, "number");
  const processes = await term.processes();
  assert.deepEqual(processes[0], { pid: info.programPid, ppid: info.pid, name: "node" });
  assert.deepEqual(processes.find((p) => p.pid === child), { pid: child, ppid: info.programPid, name: "node" });
  await term.press("q");
  await term.waitForExit();
  assert.deepEqual(await term.processes(), []);
  assert.equal((await term.info()).programPid, null);
  await assert.rejects(term.signal("TERM"), /the program has exited/);
  await term.close();
});

test("processes() leaves out a child that exited but was not reaped", async () => {
  const flag = path.join(out, `zombie-${process.pid}-${Date.now()}`);
  // exec sleep never waits for children, so the background subshell stays a zombie once it exits.
  const term = launch(["/bin/sh", "-c", 'echo ready; (while [ ! -e "$1" ]; do sleep 0.05; done) & exec sleep 30', "sh", flag], { artifacts: out });
  await term.waitForText("ready");
  const root = (await term.info()).programPid;
  let child;
  for (const deadline = Date.now() + 10000; !child && Date.now() < deadline; ) {
    child = (await term.processes()).find((p) => p.ppid === root);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.ok(child, JSON.stringify(await term.processes()));
  fs.writeFileSync(flag, "");
  let processes = await term.processes();
  for (const deadline = Date.now() + 10000; processes.some((p) => p.pid === child.pid) && Date.now() < deadline; ) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    processes = await term.processes();
  }
  assert.deepEqual(processes.map((p) => p.pid), [root]);
  assert.doesNotThrow(() => process.kill(child.pid, 0), "the child should still exist as a zombie");
  await term.close();
});

const average = (values) => values.reduce((sum, v) => sum + v, 0) / Math.max(values.length, 1);

test("a profile measures the program's whole process tree, with a series per process", async () => {
  const term = launch(["node", path.join(fixtures, "launcher.mjs")], { artifacts: out });
  await term.waitForText("busy child pid");
  const child = Number((await term.text()).match(/busy child pid (\d+)/)[1]);
  await term.startProfile();
  await new Promise((resolve) => setTimeout(resolve, 1500));
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  await term.close();
  const counters = trace.traceEvents.filter((e) => e.ph === "C");
  // The child spins a whole core; the bounds leave room for a loaded machine.
  const cpu = (name) => average(counters.filter((e) => e.name === name && e.args.cpu_percent !== undefined).map((e) => e.args.cpu_percent));
  const series = counters.find((e) => e.name.endsWith(`(pid ${child})`))?.name;
  assert.ok(series, `no series for pid ${child}: ${[...new Set(counters.map((e) => e.name))]}`);
  assert.ok(cpu(series) > 20, `${series} cpu ${cpu(series)}`);
  const program = trace.metadata.summary.program;
  assert.ok(program.cpu_percent > 25, JSON.stringify(program));
  assert.ok(program.rss_mb > 0 && program.max_rss_mb >= program.rss_mb, JSON.stringify(program));
  if (process.platform === "darwin") {
    assert.ok(program.interrupt_wakeups_per_s >= 0 && program.pkg_idle_wakeups_per_s >= 0, JSON.stringify(program));
    if ("energy_mw" in program) assert.ok(program.energy_mw >= 0, JSON.stringify(program));
  }
});

test("a profile counts short-lived children that were reaped between samples", async () => {
  const term = launch(["sh", path.join(fixtures, "reaper.sh")], { artifacts: out });
  await term.waitForText("ready");
  await term.startProfile();
  await term.press("Enter");
  await term.waitForText("reaped", { timeout: 60000 });
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  const screen = await term.text();
  await term.close();
  const seconds = [...screen.matchAll(/(\d+)m([\d.]+)s/g)].map(([, m, s]) => Number(m) * 60 + Number(s));
  assert.equal(seconds.length, 8, screen);
  // `times` printed the shell's own and its reaped children's CPU before and after the children ran. Most children
  // finish between samples, so the profile only sees their work through the shell's reaped counters.
  const sum = (values) => values.reduce((total, v) => total + v, 0);
  const truth = sum(seconds.slice(4, 8)) - sum(seconds.slice(0, 4));
  const program = trace.traceEvents.filter((e) => e.ph === "C" && e.name === "program");
  const measured = sum(program.slice(1).map((e, i) => ((e.args.cpu_percent ?? 0) / 100) * ((e.ts - program[i].ts) / 1e6)));
  assert.ok(truth > 0.03 && Math.abs(measured - truth) <= truth * 0.1 + 0.03, `measured ${measured}s, the shell's times say ${truth}s`);
});

test("a profile counts work that ends just before stopProfile()", async () => {
  const term = launch(["node", path.join(fixtures, "spin.mjs"), "30"], { artifacts: out });
  await term.waitForText("ready");
  await term.startProfile();
  await term.press("Enter");
  await term.waitForText(/used \d+us/);
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  const truth = Number((await term.text()).match(/used (\d+)us/)[1]) / 1e6;
  await term.close();
  const used = (name) => {
    const samples = trace.traceEvents.filter((e) => e.ph === "C" && e.name === name);
    return samples.slice(1).reduce((sum, e, i) => sum + ((e.args.cpu_percent ?? 0) / 100) * ((e.ts - samples[i].ts) / 1e6), 0);
  };
  const node = trace.traceEvents.find((e) => e.ph === "C" && e.name.startsWith("node (pid")).name;
  const measured = used("program");
  // The spin is shorter than one 50ms sampling interval, so it only counts if the profile reads the tree when it stops.
  // Linux counts CPU in 10ms ticks, and the profile also sees node reading the key and printing.
  const tick = process.platform === "linux" ? 0.012 : 0.002;
  assert.ok(measured >= truth * 0.95 - tick && measured <= truth * 1.1 + 0.02, `measured ${measured}s, the program's cpuUsage says ${truth}s`);
  assert.ok(Math.abs(used(node) - measured) < 0.001, `${node} used ${used(node)}s, the program ${measured}s`);
});

test("a profile counts a program's work up to its exit, even when it exits between samples", async () => {
  const term = launch(["node", path.join(fixtures, "spin.mjs"), "40", "exit"], { artifacts: out });
  await term.waitForText("ready");
  await term.startProfile();
  await term.press("Enter");
  await term.waitForExit();
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  const truth = Number((await term.text()).match(/used (\d+)us/)[1]) / 1e6;
  await term.close();
  const samples = trace.traceEvents.filter((e) => e.ph === "C" && e.name === "program");
  const measured = samples.slice(1).reduce((sum, e, i) => sum + ((e.args.cpu_percent ?? 0) / 100) * ((e.ts - samples[i].ts) / 1e6), 0);
  // The spin and the exit mostly land after the last 50ms sample, so they only count if the profile reads the program
  // after it exits and before it is reaped. The profile also sees node reading the key, printing and exiting.
  const tick = process.platform === "linux" ? 0.012 : 0.002;
  const total = (trace.metadata.summary.program.cpu_percent / 100) * (trace.metadata.durationMs / 1000);
  for (const [what, used] of [["track", measured], ["summary", total]]) {
    assert.ok(used >= truth * 0.95 - tick && used <= truth * 1.1 + 0.05, `the ${what} says ${used}s, the program's cpuUsage ${truth}s`);
  }
});

test("a profile counts the time after the program exited as idle", async () => {
  const term = launch(["node", path.join(fixtures, "burst.mjs"), "1000"], { artifacts: out });
  await term.waitForText("ready");
  const started = Date.now();
  await term.startProfile();
  await term.waitForExit();
  await new Promise((resolve) => setTimeout(resolve, Math.max(0, 2000 - (Date.now() - started))));
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  await term.close();
  const samples = trace.traceEvents.filter((e) => e.name === "program" && e.args.cpu_percent !== undefined);
  const alive = samples.filter((e) => e.args.rss_mb > 0);
  const busy = alive.reduce((sum, e) => sum + e.args.cpu_percent, 0) / alive.length;
  const program = trace.metadata.summary.program;
  assert.ok(samples.some((e) => e.args.rss_mb === 0), "no samples after the exit");
  assert.ok(program.cpu_percent > busy * 0.2 && program.cpu_percent < busy * 0.8, `average ${program.cpu_percent}, busy ${busy}`);
  assert.ok(program.rss_mb < program.max_rss_mb, JSON.stringify(program));
});

test("a profile measures the terminal too: its cpu and memory, and the time it spends parsing the program's output", async () => {
  // A 256x256 RGBA kitty image every 10ms, as a program that draws frames with kitty graphics would send them. Big
  // enough that the terminal's CPU shows on Linux, which counts it in 10ms ticks.
  const spam = `const data = Buffer.alloc(256 * 256 * 4, 200).toString("base64"); setInterval(() => process.stdout.write("\\x1b_Ga=T,f=32,s=256,v=256,i=7,q=2;" + data + "\\x1b\\\\"), 10); console.log("drawing");`;
  const term = launch(["node", "-e", spam], { artifacts: out });
  await term.waitForText("drawing");
  await term.startProfile();
  await pause(1000);
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  const { pid } = await term.info();
  await term.close();
  const terminal = trace.metadata.summary.terminal;
  assert.ok(terminal.cpu_percent > 0 && terminal.rss_mb > 0 && terminal.max_rss_mb >= terminal.rss_mb, JSON.stringify(terminal));
  assert.ok(terminal.samples >= 10 && terminal.output_batches > 10, JSON.stringify(terminal));
  assert.ok(terminal.parse_ms > 0 && terminal.output_ms >= terminal.parse_ms, JSON.stringify(terminal));
  const counters = trace.traceEvents.filter((e) => e.ph === "C" && e.name === "terminal");
  assert.ok(counters.some((e) => e.args.cpu_percent > 0), "no terminal cpu in the trace");
  assert.ok(!trace.traceEvents.some((e) => e.ph === "C" && e.name.endsWith(`(pid ${pid})`)), "the engine is not one of the program's processes");
  const batches = trace.traceEvents.filter((e) => e.name === "output");
  assert.ok(batches.length > 10 && batches.every((e) => e.ph === "X" && e.dur >= e.args.parse_ms * 1000 - 1 && e.args.bytes > 0));
  assert.ok(batches.some((e) => e.args.parse_ms > 0));
  // Nothing renders without a screenshot or a recording.
  assert.ok(!trace.traceEvents.some((e) => e.name === "video frame"));
});

test("a process that execs keeps one profile track", async () => {
  const term = launch(["sh", "-c", `echo go $$; sleep 0.3; exec node ${path.join(fixtures, "burst.mjs")} 300`], { artifacts: out });
  await term.waitForText(/go \d+/);
  const pid = Number((await term.text()).match(/go (\d+)/)[1]);
  await term.startProfile();
  await term.waitForExit();
  const trace = JSON.parse(fs.readFileSync(await term.stopProfile(), "utf8"));
  await term.close();
  const names = new Set(trace.traceEvents.filter((e) => e.ph === "C" && e.name.endsWith(`(pid ${pid})`)).map((e) => e.name));
  // macOS's sh is bash.
  assert.equal(names.size, 1, [...names].join(", "));
  const [name] = names;
  assert.match(name, /^(sh|bash|dash) /);
  const root = trace.traceEvents.filter((e) => e.name === name && e.args.cpu_percent !== undefined);
  assert.ok(root.some((e) => e.args.cpu_percent > 0), "the exec'd node's work is on the shell's track");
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

test("OSC 7501 status reports become records that toHaveStatus waits on", async () => {
  const term = launch(["node", path.join(fixtures, "status.mjs")], { artifacts: out });
  await expect(term).toHaveStatus({ state: "working", progress: 40, title: "Fix the bug" });
  await expect(term).toHaveStatus({ id: "agents/a1", state: "working", app: "demo" });
  assert.deepEqual(await term.status(), [
    { id: null, state: "working", kind: null, progress: 40, app: "demo", title: "Fix the bug", msg: null },
    { id: "agents/a1", state: "working", kind: null, progress: null, app: "demo", title: null, msg: null },
  ]);
  await expect(term).not.toHaveStatus({ state: "done" });
  await assert.rejects(
    expect(term).toHaveStatus({ state: "done" }, { timeout: 100 }),
    /expected a status record matching \{ state: 'done', id: null \} within 100ms, but the records are \[.*state: 'working'.*\]; the last report was accepted$/,
  );

  const pending = expect(term).toHaveStatus({ state: "blocked", kind: "permission" });
  await term.press("n");
  await pending;
  await expect(term).toHaveStatus({ msg: "Run ls?" });
  await expect(term).not.toHaveStatus({ progress: 40 });

  await term.press("y");
  await expect(term).toHaveStatus({ state: "done" });
  await expect(term).not.toHaveStatus({ id: "agents/a1" });
  assert.deepEqual((await term.status()).map((r) => r.id), [null]);

  await term.press("x");
  await term.waitForText("sent a bad report");
  await term.press("q");
  await term.waitForExit();
  await expect(term).toHaveStatus({ state: "done", app: "demo" });
  const reports = await term.statusReports();
  assert.deepEqual(
    reports.map((r) => [r.verdict, r.record?.state ?? r.reason]),
    [["accepted", "working"], ["accepted", "working"], ["accepted", "blocked"], ["cleared", "clear"], ["accepted", "done"], ["ignored", "unknown state: busy"]],
  );
  assert.equal(reports[5].body, "state=busy");
  assert.ok(reports.every((r, i) => r.at >= (reports[i - 1]?.at ?? 0) && Math.abs(r.at - Date.now()) < 60_000));
  await assert.rejects(expect(term).toHaveStatus({ state: "working" }, { timeout: 1000 }), /before the program exited.*the last report was ignored: unknown state: busy/);
  await term.close();
});

test("the OSC 7501 support query is answered under programStatus, on in full and off in xterm", async () => {
  const ask = `process.stdin.setRawMode(true); process.stdout.write("\\x1b]7501;?\\x07"); const t = setTimeout(() => { console.log("no reply"); process.exit(0); }, 500); process.stdin.on("data", (d) => { clearTimeout(t); console.log(JSON.stringify(d.toString())); process.exit(0); });`;
  const full = launch(["node", "-e", ask], { artifacts: out });
  await expect(full).toHaveText('"\\u001b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\\u0007"');
  await full.close();
  const xterm = launch(["node", "-e", ask], { artifacts: out, capabilities: "xterm" });
  await expect(xterm).toHaveText("no reply");
  assert.equal(xterm.capabilities.programStatus, false);
  await xterm.close();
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

const kittyClipboard = (args = [], options = {}) => launch(["node", path.join(fixtures, "kitty-clipboard.mjs"), ...args], { artifacts: out, ...options });
const sha = (bytes) => crypto.createHash("sha256").update(bytes).digest("hex").slice(0, 12);

test("kitty clipboard: a paste event replaces bracketed paste, and its one-time password reads the image", async () => {
  const term = kittyClipboard(["--enable"]);
  await term.waitForText("mode 5522: 1");
  assert.match(await term.text(), /mode 5522: 2\nmode 5522: 1/);
  assert.equal((await term.screen()).pasteEvents, true);
  const png = crypto.randomBytes(20000);
  await term.setClipboard({ "image/png": png, "text/plain": "shot.png" });
  await term.paste();
  await term.waitForText(`read OK image/png=20000:${sha(png)} packets=7`);
  assert.match(await term.text(), /read OK event list="image\/png text\/plain\\n" packets=3/);
  assert.doesNotMatch(await term.text(), /bracketed paste/);
  await term.press("r");
  await term.waitForText("read EPERM  packets=1");
  await term.press("l");
  await term.waitForText('read OK list="image/png text/plain\\n" packets=3');
  await term.press("t");
  await term.press("i");
  await term.waitForText("read EPERM id=req-7  packets=1");
  await term.press("p");
  await term.waitForText("read ENOSYS  packets=1");
  await term.paste("typed text");
  await term.waitForText('bracketed paste: "typed text"');
  await term.close();
});

test("kitty clipboard: clipboardRead answers data reads, text aliases and ids, and paste() sends nothing for a clipboard without text", async () => {
  const term = kittyClipboard([], { capabilities: { clipboardRead: true } });
  await term.waitForText("mode 5522: 2");
  assert.equal((await term.screen()).pasteEvents, false);
  await term.setClipboard("hello");
  await term.press("i");
  await term.waitForText('read OK id=req-7 list="text/plain\\n" text/plain=5:2cf24dba5fb0 packets=4');
  await term.setClipboard({ "image/png": new Uint8Array([1, 2, 3]) });
  await term.paste();
  await term.press("b");
  await term.waitForText('read OK list="image/png\\n" image/png=3:039058c6f2c0 packets=4');
  await term.close();
});

test("kitty clipboard: a multi-chunk write replaces the clipboard and wakes a waiting read", async () => {
  const term = kittyClipboard();
  await term.waitForText("mode 5522: 2");
  await term.setClipboard("before");
  const written = expect(term).toHaveClipboard("written by the program");
  await term.press("w");
  await written;
  await term.waitForText("write DONE id=w1");
  const data = await term.clipboardData();
  assert.deepEqual(Object.keys(data), ["image/png", "text/plain"]);
  assert.deepEqual(data["image/png"], new Uint8Array(10000).fill(7));
  await term.press("x");
  await term.waitForText("write EINVAL");
  assert.equal(await term.clipboard(), "written by the program");
  await term.close();

  const denied = kittyClipboard([], { capabilities: { clipboard: false } });
  await denied.waitForText("mode 5522: 2");
  await denied.press("w");
  await denied.waitForText("write EPERM");
  assert.deepEqual(await denied.clipboardData(), {});
  assert.equal(await denied.clipboard(), null);
  await denied.close();
});

test("kitty clipboard: presets without it ignore OSC 5522 and mode 5522", async () => {
  const term = kittyClipboard(["--enable"], { capabilities: "xterm" });
  await term.waitForText("mode 5522: 0");
  await term.setClipboard({ "text/plain": "plain", "image/png": new Uint8Array([1]) });
  await term.press("l");
  await term.paste();
  await term.waitForText('bracketed paste: "plain"');
  assert.doesNotMatch(await term.text(), /read/);
  assert.equal((await term.screen()).pasteEvents, false);
  await term.setClipboard({ "image/png": new Uint8Array([1]) });
  await term.paste();
  await term.paste("after");
  await term.waitForText('bracketed paste: "after"');
  assert.equal((await term.text()).match(/bracketed paste/g).length, 2);
  await term.close();
});

test("kitty clipboard: replies, small or 5MB, reach a program that stops reading without stalling the terminal", async () => {
  for (const size of [12_000, 5_000_000]) {
    const term = kittyClipboard([], { capabilities: { clipboardRead: true } });
    await term.waitForText("mode 5522: 2");
    const png = crypto.randomBytes(size);
    await term.setClipboard({ "image/png": png });
    const started = Date.now();
    await term.press("s");
    await term.waitForText("not reading");
    await term.screen();
    await term.screenshot();
    assert.ok(Date.now() - started < 1500, `with ${size} bytes the terminal took ${Date.now() - started}ms to answer while the program wasn't reading`);
    await term.waitForText(`read OK image/png=${size}:${sha(png)}`, { timeout: 20000 });
    await term.close();
  }
});

test("writeSize: the terminal writes to the program in Ghostty's 64-byte pieces, or all at once with 0", async () => {
  const text = "x".repeat(256 * 1024);
  const reads = {};
  for (const writeSize of [undefined, 0]) {
    const term = launch(["node", path.join(fixtures, "paste-reads.mjs")], { artifacts: out, capabilities: { writeSize } });
    await term.waitForText("ready");
    await term.paste(text);
    const line = await term.waitForText(/pasted \d+ bytes in \d+ reads/, { timeout: 20000 });
    const [, bytes, count] = /pasted (\d+) bytes in (\d+) reads/.exec(line).map(Number);
    assert.equal(bytes, text.length + 12);
    reads[writeSize ?? "default"] = count;
    await term.close();
  }
  // Reads can merge pieces when the program falls behind, so compare counts rather than expect one read per piece.
  assert.ok(reads.default > 4 * reads[0], `64-byte writes took ${reads.default} reads, whole writes ${reads[0]}`);
  assert.throws(() => launch("true", { capabilities: { writeSize: -1 } }), /capabilities\.writeSize must be a whole number of bytes/);
});

test("XTVERSION answers like the imitated terminal, or as set", async () => {
  const zon = fs.readFileSync(path.join(import.meta.dirname, "..", "..", "..", "engine", "vendor", "libghostty-vt", "build.zig.zon"), "utf8");
  const version = /\.version = "([^"]+)"/.exec(zon)[1];
  const cases = [
    [undefined, `"ghostty ${version}"`],
    ["xterm", '"XTerm(414)"'],
    ["tmux", '"tmux 3.8"'],
    ["apple-terminal", "none"],
    [{ preset: "tmux", xtversion: "kitty(0.42.1)" }, '"kitty(0.42.1)"'],
    [{ xtversion: "" }, "none"],
  ];
  await Promise.all(
    cases.map(async ([capabilities, expected]) => {
      const term = launch(["node", path.join(fixtures, "xtversion.mjs")], { artifacts: out, capabilities });
      await term.waitForText(`xtversion: ${expected}`);
      await term.close();
    }),
  );
});

test("xtversion must fit libghostty's reply and have no control characters", async () => {
  const fits = launch(["node", path.join(fixtures, "xtversion.mjs")], { artifacts: out, capabilities: { xtversion: "x".repeat(281) } });
  await fits.waitForText(`xtversion: "${"x".repeat(20)}`);
  await fits.close();
  const cases = [
    ["x".repeat(282), /capabilities\.xtversion is 282 bytes; the most libghostty can send is 281/],
    ["é".repeat(141), /capabilities\.xtversion is 282 bytes/],
    ["kitty\x1b\\", /control characters \(found U\+001B\)/],
    ["a\x7f", /found U\+007F/],
    ["a\u009c", /found U\+009C/],
  ];
  for (const [xtversion, message] of cases) {
    const bad = launch(["node", path.join(fixtures, "xtversion.mjs")], { artifacts: out, capabilities: { xtversion } });
    await assert.rejects(bad.waitForText("xtversion"), message);
    await bad.close();
  }
});

const resumeFixture = path.join(fixtures, "resume.mjs");
const resumeCommand = [process.execPath, resumeFixture];
const resumeArgv = [process.execPath, resumeFixture, "--resume"];
const resumeOptions = { artifacts: out, isolate: true, capabilities: { programResume: true } };
const fingerprint = (token) => `token:${token.length}:${crypto.createHash("sha256").update(token).digest("hex").slice(0, 12)}`;

test("programResume gives each terminal a fresh OSC7577_TOKEN and never passes on an inherited one", async () => {
  const inherited = "inherited-token-from-the-parent-terminal";
  const saved = process.env.OSC7577_TOKEN;
  process.env.OSC7577_TOKEN = inherited;
  try {
    const off = launch(resumeCommand, { artifacts: out, isolate: true });
    await expect(off).toHaveText("token:none");
    await assert.rejects(off.resumeRecord(), /program resume is off/);
    await assert.rejects(off.resume(), /program resume is off/);
    await off.close();

    const on = launch(resumeCommand, resumeOptions);
    const other = launch(resumeCommand, resumeOptions);
    const token = await on.waitForText(/token:\S+/);
    assert.match(token, /^token:32:/);
    assert.notEqual(token, fingerprint(inherited));
    assert.notEqual(await other.waitForText(/token:\S+/), token);
    await on.close();
    await other.close();

    const given = launch(resumeCommand, { ...resumeOptions, env: { OSC7577_TOKEN: "dummy-token-replace-me" } });
    await expect(given).toHaveText(fingerprint("dummy-token-replace-me"));
    await expect(given).toHaveResumeRecord({ argv: resumeArgv });
    await given.close();

    for (const token of ["", "too-short", "has spaces in it so it is no good", "x".repeat(65)]) {
      const bad = launch(resumeCommand, { ...resumeOptions, env: { OSC7577_TOKEN: token } });
      await assert.rejects(bad.waitForText("count"), /OSC7577_TOKEN in env must be 22 to 64 characters/);
      await bad.close();
    }

    const swallowed = launch(resumeCommand, { artifacts: out, isolate: true, env: { OSC7577_TOKEN: "dummy-token-replace-me" } });
    await expect(swallowed).toHaveText("count:0 last:start");
    assert.equal((await swallowed.text()).split("\n")[0], "count:0 last:start");
    await swallowed.close();
  } finally {
    if (saved === undefined) delete process.env.OSC7577_TOKEN;
    else process.env.OSC7577_TOKEN = saved;
  }
});

test("resume reports are checked: a bad mac is ignored, a relative argv is rejected and clears the record", async () => {
  const term = launch(resumeCommand, resumeOptions);
  await expect(term).toHaveResumeRecord({ argv: resumeArgv, cwd: fs.realpathSync(process.cwd()) });
  const record = await term.resumeRecord();
  assert.equal(record.pid, (await term.info()).programPid);
  assert.ok(Math.abs(record.time - Date.now() / 1000) < 5);
  assert.deepEqual(await term.resumeReports(), [{ verdict: "accepted", pid: record.pid, time: record.time, argv: resumeArgv }]);

  await term.press("b");
  await expect(term).toHaveText("last:b");
  assert.deepEqual((await term.resumeReports()).at(-1), { verdict: "ignored", reason: "mac does not match" });
  assert.deepEqual(await term.resumeRecord(), record);

  await term.press("r");
  await expect(term).toHaveText("last:r");
  const rejected = (await term.resumeReports()).at(-1);
  assert.equal(rejected.verdict, "rejected");
  assert.equal(rejected.reason, "argv[0] is a relative path: ./run.sh");
  assert.deepEqual(rejected.argv, ["./run.sh"]);
  assert.equal(await term.resumeRecord(), null);
  await expect(term).not.toHaveResumeRecord();
  await assert.rejects(expect(term).toHaveResumeRecord(undefined, { timeout: 100 }), /expected a resume record within 100ms, but the record is empty; the last report was rejected: argv\[0\] is a relative path: \.\/run\.sh/);
  await assert.rejects(term.resume(), /^Error: no resume record: the last report was rejected: argv\[0\] is a relative path: \.\/run\.sh$/);
  await term.press("a");
  await expect(term).toHaveText("count:1 last:a", { timeout: 1000 });
  await term.close();
});

test("closing keeps the resume record and resume() brings the program back with its state", async () => {
  const term = launch(resumeCommand, { ...resumeOptions, name: "counter" });
  await expect(term).toHaveText("count:0");
  await term.press("a");
  await term.press("a");
  await expect(term).toHaveText("count:2 last:a");
  await expect(term).toHaveResumeRecord({ argv: resumeArgv });
  await term.close();
  assert.deepEqual((await term.resumeRecord()).argv, resumeArgv);
  assert.ok((await term.resumeReports()).every((report) => report.verdict === "accepted"));

  const resumed = await term.resume();
  assert.equal(await term.resume(), resumed);
  assert.notEqual(resumed.id, term.id);
  assert.equal(resumed.name, "counter");
  assert.deepEqual(resumed.command, resumeArgv);
  await expect(resumed).toHaveText("count:2 last:start");
  await expect(resumed).toHaveResumeRecord({ argv: resumeArgv });
  assert.notEqual((await resumed.resumeRecord()).pid, (await term.resumeRecord()).pid);
  await resumed.press("a");
  await expect(resumed).toHaveText("count:3");

  await resumed.press("q");
  await expect(resumed).toHaveExited({ code: 0 });
  await expect(resumed).not.toHaveResumeRecord();
  assert.equal((await resumed.resumeReports()).at(-1).verdict, "cleared");
  await resumed.close();
  assert.equal(await resumed.resumeRecord(), null);
  await assert.rejects(resumed.resume(), /no resume record: the last report was cleared/);
});

test("the record goes away when its owner exits, and a missing reported cwd is not resumed", async () => {
  const term = launch(resumeCommand, resumeOptions);
  await expect(term).toHaveResumeRecord();
  await term.press("x");
  await expect(term).toHaveExited();
  await expect(term).not.toHaveResumeRecord();
  await term.close();

  const nested = launch(["/bin/sh", "-c", `"$0" "$1"; echo shell still here; sleep 5`, ...resumeCommand], resumeOptions);
  await expect(nested).toHaveResumeRecord();
  assert.notEqual((await nested.resumeRecord()).pid, (await nested.info()).programPid);
  await nested.press("x");
  await expect(nested).toHaveText("shell still here");
  await expect(nested).not.toHaveResumeRecord();
  await nested.close();

  const moved = launch(resumeCommand, resumeOptions);
  await moved.press("c");
  await expect(moved).toHaveResumeRecord({ argv: resumeArgv, cwd: "/no/such/dir" });
  await assert.rejects(moved.resume(), /not resuming: the reported working directory \/no\/such\/dir no longer exists/);

  const elsewhere = launch(resumeCommand, resumeOptions);
  await elsewhere.press("c");
  await expect(elsewhere).toHaveResumeRecord({ cwd: "/no/such/dir" });
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-resume-cwd-")));
  const there = await elsewhere.resume({ cwd: dir });
  await expect(there).toHaveText(`cwd:${dir}`);
  await assert.rejects(there.resume({ cwd: "/no/such/dir" }), /not resuming: the working directory \/no\/such\/dir does not exist/);

  const gone = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-resume-gone-")));
  const wrapped = launch(["/usr/bin/env", ...resumeCommand], { ...resumeOptions, cwd: gone });
  await expect(wrapped).toHaveResumeRecord({ cwd: gone });
  assert.equal(wrapped.name, "env");
  await wrapped.close();
  fs.rmSync(gone, { recursive: true });
  await assert.rejects(wrapped.resume(), new RegExp(`not resuming: the working directory ${gone} does not exist`));
  const named = await wrapped.resume({ cwd: os.tmpdir() });
  assert.equal(named.name, "env");
  await expect(named).toHaveText("count:0 last:start");
  await named.close();
});

test("closing waits for a resume owner that saves its state on SIGHUP before resume() starts it again", async () => {
  const term = launch(resumeCommand, { ...resumeOptions, env: { RESUME_FIXTURE_SAVE_ON_HUP: "1" } });
  await term.press("a");
  await expect(term).toHaveText("count:1 last:a");
  await expect(term).toHaveResumeRecord({ argv: resumeArgv });
  const started = Date.now();
  await term.close();
  assert.ok(Date.now() - started >= 250, "close waited for the owner to exit");
  const resumed = await term.resume();
  await expect(resumed).toHaveText("count:101 last:start");
  await resumed.close();

  const outside = launch(resumeCommand, resumeOptions);
  await outside.press("d");
  const pid = Number((await outside.waitForText(/last:d\d+/)).slice(6));
  await expect(outside).toHaveResumeRecord();
  assert.equal((await outside.resumeRecord()).pid, pid);
  const leaving = Date.now();
  await outside.close();
  assert.ok(Date.now() - leaving < 1000, "an owner outside the terminal's session is not waited for");
  process.kill(pid, "SIGKILL");

  const quick = launch(resumeCommand, resumeOptions);
  await expect(quick).toHaveResumeRecord();
  const closing = Date.now();
  await quick.close();
  assert.ok(Date.now() - closing < 250, "an owner that exits on SIGHUP right away is not waited for long");
});

test("a terminal too large for a video is recorded smaller", async () => {
  for (const [rows, by] of [[30, 1], [120, 2]]) {
    const term = launch(["sleep", "30"], { artifacts: out, record: true, rows });
    const { width, height } = await term.info();
    const { path: clip } = await term.startRecording();
    await term.stopRecording(clip);
    const { video } = await term.close();
    for (const file of [video, clip]) {
      const size = mp4(file);
      assert.deepEqual([size.width, size.height], [width, height].map((n) => Math.ceil(Math.ceil(n / by) / 2) * 2));
    }
  }
});

test("titleBar shows the window title in screenshots and videos and keeps coordinates right", async () => {
  const term = launch(menu, { artifacts: out, titleBar: true });
  await expect(term).toHaveText("demo menu");
  const { titleBarHeight, height, padding, cellHeight, rows } = await term.info();
  assert.ok(titleBarHeight > 0);
  assert.ok(height - (titleBarHeight + 2 * padding + rows * cellHeight) <= 1);
  const [plain] = await term.find("Run tests");
  const [matched] = await term.find(/Run tests/);
  assert.deepEqual(matched, plain);
  await term.getByText("Run tests").click();
  await expect(term).toHaveText("You picked Run tests");
  await term.close();

  const program = `process.stdin.setRawMode(true); process.stdout.write("\\x1b]2;first\\x07\\x1b[41m \\x1b[0m"); process.stdin.once("data", () => { process.stdout.write("\\x1b]2;second\\x07"); }); setTimeout(() => {}, 60000);`;
  for (const titleBar of [true, false]) {
    const titled = launch([process.execPath, "-e", program], { artifacts: out, titleBar, cols: 40, rows: 4 });
    await expect(titled).toHaveTitle("first");
    if (titleBar) await expect(titled).toHaveColorAt({ col: 0, row: 0 }, (await titled.styles())[0][0].bg);
    const before = await titled.pixels();
    await titled.press("Enter");
    await expect(titled).toHaveTitle("second");
    const after = await titled.pixels();
    assert.equal(Buffer.from(before.rgba).equals(Buffer.from(after.rgba)), !titleBar);
    await titled.close();
  }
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

const glitch = path.join(fixtures, "glitch.mjs");

async function typeEach(term, keys) {
  for (const key of keys) {
    await term.type(key);
    await term.waitForText(`row: ok ${key}`);
  }
}

test("frames() sees every one-frame glitch, every time", async () => {
  const term = launch(["node", glitch], { artifacts: out, cols: 40, rows: 5 });
  await term.waitForText("row: ok");
  const keys = "abcdefghij";
  for (let round = 0; round < 5; round++) {
    const { result, frames } = await term.frames(async () => {
      await typeEach(term, keys);
      return "done";
    });
    assert.equal(result, "done");
    assert.deepEqual(
      frames.map((frame) => frame.text),
      [...keys].flatMap((key) => ["row: WRAPPED", `row: ok ${key}`]),
    );
    assert.ok(frames.every((frame, i) => i === 0 || frame.at >= frames[i - 1].at));
    assert.equal(frames[0].screen.cols, 40);
    assert.equal(frames[0].screen.lines[0], "row: WRAPPED");
  }
  await term.close();
});

test("assertions and locators resolve on the presented frame that satisfies them, not on a timer", async () => {
  const term = launch(["node", path.join(fixtures, "changes.mjs")], { artifacts: out, cols: 30, rows: 6 });
  await term.waitForText("count: 0");
  const checks = [
    (n) => expect(term).toHaveScreen(`count: ${n}`),
    (n) => expect(term).toHaveTitle(`count ${n}`),
    (n) => expect(term).toHaveCursorAt({ col: 0, row: (n % 4) + 1 }),
    (n) => expect(term).toHaveClipboard(`copy ${n}`),
    (n) => expect(term).not.toHaveText(`count: ${n - 1}`),
    (n) => expect(term.getByText(`count: ${n}`)).toHaveCount(1),
    (n) => expect(term.getByText(`count: ${n}`)).toBeVisible(),
    (n) => term.getByText(`count: ${n}`).box(),
  ];
  const started = performance.now();
  const resolved = [];
  const { frames } = await term.frames(async () => {
    for (const [i, check] of checks.entries()) {
      await term.press("n");
      await check(i + 1);
      resolved.push(performance.now() - started);
    }
  });
  // The capture starts after `started`, so each lag is an upper bound. Polling every 30ms lagged up to 30ms, about 31ms here.
  const lags = resolved.map((at, i) => at - frames.find((frame) => frame.text === `count: ${i + 1}`).at);
  assert.ok(lags.every((lag) => lag < 25), `lags after the frame: ${lags.map((lag) => lag.toFixed(1)).join(", ")}ms`);
  await term.close();
});

test("an assertion sees a state that lasts 10ms, shorter than any polling interval", async () => {
  const term = launch(["node", path.join(fixtures, "changes.mjs")], { artifacts: out, cols: 30, rows: 6 });
  await term.waitForText("count: 0");
  for (let n = 1; n <= 4; n++) {
    await term.press("f");
    await expect(term).toHaveScreen(`flash ${n}`, { timeout: 1000 });
    await expect(term.getByText(`idle ${n}`)).toBeVisible();
  }
  await term.close();
});

test("frames() counts each batch as a frame without synchronized output", async () => {
  for (const [args, capabilities] of [[["plain"], undefined], [[], { synchronizedOutput: false }]]) {
    const term = launch(["node", glitch, ...args], { artifacts: out, cols: 40, rows: 5, capabilities });
    await term.waitForText("row: ok");
    const { frames } = await term.frames(() => typeEach(term, "abc"));
    const texts = frames.map((frame) => frame.text);
    assert.deepEqual(texts.filter((text) => text.startsWith("row: ok")), ["row: ok a", "row: ok b", "row: ok c"]);
    assert.ok(texts.every((text) => text === "row: WRAPPED" || text.startsWith("row: ok")), texts.join(" | "));
    await term.close();
  }
});

test("frames() renders pixels of a region for each frame", async () => {
  const term = launch(["node", glitch], { artifacts: out, cols: 40, rows: 5 });
  await term.waitForText("row: ok");
  const { cellWidth, cellHeight, padding } = await term.info();
  const region = { x: padding + 4 * cellWidth, y: padding, w: cellWidth, h: cellHeight };
  const background = (await term.pixels({ region })).at(region.x, region.y);
  const { frames } = await term.frames(() => typeEach(term, "ab"), { pixels: { region } });
  assert.equal(frames.length, 4);
  for (const frame of frames) {
    const pixels = await frame.pixels();
    assert.deepEqual([pixels.x, pixels.y, pixels.width, pixels.height], [region.x, region.y, region.w, region.h]);
    const expected = frame.text === "row: WRAPPED" ? [200, 30, 40, 255] : background;
    assert.deepEqual(pixels.at(region.x + 1, region.y + 1), expected, frame.text);
  }
  const { frames: plain } = await term.frames(() => typeEach(term, "c"));
  await assert.rejects(plain[0].pixels(), /pixels: true/);
  await assert.rejects(frames[0].pixels(), /newer/);
  await assert.rejects(term.frames(async () => {}, { pixels: { region: { x: 0, y: 0, w: 99999, h: 1 } } }), /not inside/);
  await term.close();
});

test("frames() rejects past maxFrames, nested calls, and stops when the action throws", async () => {
  const term = launch(["node", glitch], { artifacts: out, cols: 40, rows: 5 });
  await term.waitForText("row: ok");
  await assert.rejects(term.frames(() => typeEach(term, "abc"), { maxFrames: 3 }), /more than 3 frames.*maxFrames/);
  await assert.rejects(
    term.frames(() => term.frames(async () => {})),
    /already capturing/,
  );
  await assert.rejects(
    term.frames(async () => {
      await typeEach(term, "d");
      throw new Error("boom");
    }),
    /boom/,
  );
  const { frames } = await term.frames(() => typeEach(term, "e"));
  assert.deepEqual(frames.map((frame) => frame.text), ["row: WRAPPED", "row: ok e"]);
  await term.close();
});

test("frames() waits for an open synchronized update to be presented before stopping", async () => {
  const program = `process.stdin.setRawMode(true); process.stdout.write("ready"); process.stdin.on("data", () => { process.stdout.write("\\x1b[?2026h\\x1b[2J\\x1b[Hlate"); setTimeout(() => process.stdout.write("!\\x1b[?2026l"), 150); });`;
  const term = launch(["node", "-e", program], { artifacts: out, cols: 20, rows: 3 });
  await term.waitForText("ready");
  const { frames } = await term.frames(async () => {
    await term.type("x");
    await term.waitForText("late");
  });
  assert.deepEqual(frames.map((frame) => frame.text), ["late!"]);
  await term.close();
});

const torn = path.join(fixtures, "torn.mjs");

test("waits, reads and screenshots see a synchronized update only once it is presented", async () => {
  const term = launch(["node", torn], { artifacts: out, cols: 20, rows: 6, cursor: false });
  await term.waitForText("ready");
  const typed = Date.now();
  await term.type("x");
  await new Promise((resolve) => setTimeout(resolve, 100));
  assert.equal(await term.text(), "ready", "the open update is not shown yet");
  await term.waitForText("Done");
  assert.ok(Date.now() - typed >= 250, `resolved after ${Date.now() - typed}ms, before the update closed`);
  assert.equal(await term.text(), "Done\nrow 2\nrow 3\nrow 4\nrow 5");
  const { cellHeight, padding } = await term.info();
  const shot = readPng((await term.screenshot()).path);
  const [x, y] = [padding + 1, padding + 4 * cellHeight + Math.floor(cellHeight / 2)];
  const at = (y * shot.width + x) * 3;
  assert.deepEqual([...shot.rgb.subarray(at, at + 3)], [20, 180, 60], "the screenshot has the last row the update drew");
  await term.close();
});

test("an update left open is presented after a second, and a wait on it resolves without more output", async () => {
  const term = launch(["node", torn, "never-close"], { artifacts: out, cols: 20, rows: 4 });
  await term.waitForText("ready");
  const typed = Date.now();
  await term.type("x");
  await term.waitForText("Done", { timeout: 10000 });
  const took = Date.now() - typed;
  assert.ok(took >= 900 && took < 5000, `resolved after ${took}ms`);
  assert.equal(await term.text(), "Done");
  await term.close();
});

const drag = ["node", path.join(fixtures, "drag.mjs")];
const dragResult = async (term) => {
  const pattern = /moves (\d+) took (\d+) from (\S+) to (\S+) gaps \S*[\s\S]*arrived (\d+) (\S*) up (\d+)/;
  const [, moves, took, from, to, pressed, arrived, up] = (await term.waitForText(pattern)).match(pattern);
  // Wall-clock times the program read each move and the release, comparable with Date.now() in the test.
  const at = (offset) => Number(pressed) + Number(offset);
  return { moves: Number(moves), took: Number(took), from, to, arrived: arrived.split(",").filter(Boolean).map(at), released: at(up) };
};

test("drag with a duration spreads its moves over it", async () => {
  const term = launch(drag, { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  const started = Date.now();
  await term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 10, duration: 300 });
  const elapsed = Date.now() - started;
  const result = await dragResult(term);
  assert.equal(result.moves, 10);
  assert.deepEqual([result.from, result.to], ["3,3", "61,5"]);
  // Move i is due 30ms * i after the drag started; on a busy machine it can arrive late, but never early.
  result.arrived.forEach((at, i) => assert.ok(at >= started + 30 * (i + 1), `move ${i + 1} arrived ${at - started}ms after the drag started`));
  assert.ok(result.released >= started + 300, `the release arrived ${result.released - started}ms after the drag started`);
  assert.ok(elapsed >= 300, `drag resolved after ${elapsed}ms`);
  await term.close();
});

test("drag without a duration sends its moves back to back", async () => {
  const term = launch(drag, { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  await term.drag({ col: 2, row: 2 }, { col: 60, row: 4 });
  const result = await dragResult(term);
  assert.equal(result.moves, 5);
  assert.ok(result.took < 200, `took ${result.took}ms`);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 0 }), /steps/);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { duration: -5 }), /duration/);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 10001 }), /from 1 to 10000/);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { duration: 600001 }), /10 minutes/);
  await term.close();
});

test("drag moves are encoded with the mouse modes the program turned on after the press", async () => {
  const term = launch([...drag, "late"], { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  await term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 6, duration: 300 });
  const result = await dragResult(term);
  assert.equal(result.moves, 6);
  assert.deepEqual([result.from, result.to], ["3,3", "61,5"]);
  await term.close();
});

test("a drag in cells still ends on its cell when the font size changes mid-drag", async () => {
  const term = launch(drag, { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  let done = false;
  const dragged = term.drag({ col: 0, row: 0 }, { col: 5, row: 1 }, { duration: 2000 }).then(() => (done = true));
  await term.setFontSize(20);
  assert.equal(done, false, "the zoom landed after the drag");
  await dragged;
  const result = await dragResult(term);
  assert.deepEqual([result.from, result.to], ["1,1", "6,2"]);
  await term.close();
});

test("a drag cut short by the program exiting after the press resolves, and one after the exit rejects", async () => {
  const term = launch([...drag, "exit"], { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  await term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 10, duration: 1000 });
  await term.waitForExit();
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }), /program has exited/);
  await term.close();
});

test("keys pressed while the program quits on the first one resolve", async () => {
  const term = launch("sleep 30", { artifacts: out });
  await term.press(["ctrl+c", "ctrl+c"], { count: 20 });
  assert.deepEqual(await term.waitForExit(), { exitCode: null, signal: "SIGINT" });
  await term.close();
});

test("a paste queued behind a drag is bracketed when the program turned bracketed paste on during the drag", async () => {
  const term = launch([...drag, "paste"], { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  await Promise.all([term.drag({ col: 2, row: 2 }, { col: 60, row: 2 }, { steps: 5, duration: 300 }), term.paste("hello")]);
  await term.waitForText("bracketed paste: hello");
  await term.close();
});

test("drag says which option is not a number", async () => {
  const term = launch(drag, { artifacts: out, cols: 100, rows: 6 });
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: NaN }), /drag steps must be a whole number, got NaN/);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { steps: 2.5 }), /drag steps/);
  await assert.rejects(term.drag({ col: 2, row: 2 }, { col: 60, row: 4 }, { duration: Infinity }), /drag duration must be a finite number of milliseconds, got Infinity/);
  await term.close();
});

test("a type delay goes between characters, so the next input follows the last one after the usual 5ms", async () => {
  const term = launch(["node", path.join(fixtures, "keytimes.mjs")], { artifacts: out });
  await term.waitForText("ready");
  await term.type("a", { delay: 1000 });
  await term.press("b");
  await term.waitForText("key b at");
  const at = Number(/key b at (\d+)/.exec(await term.text())?.[1]);
  assert.ok(at < 200, `b arrived ${at}ms after a`);
  await term.close();
});

test("queued input options are bounded", async () => {
  const term = launch(drag, { artifacts: out, cols: 100, rows: 6 });
  await term.waitForText("drag me");
  await assert.rejects(term.type("ab", { delay: 600001 }), /type delay must be a whole number from 0 to 600000/);
  await assert.rejects(term.click({ col: 1, row: 1 }, { count: 1001 }), /click count must be a whole number from 1 to 1000/);
  await assert.rejects(term.wheel(5000), /wheel deltaY/);
  await assert.rejects(term.press("a", { count: 1001 }), /press count/);
  await term.close();
});

const mouseReads = async (term, act) => {
  await term.waitForText("ready");
  await act();
  await term.type("q");
  await term.waitForText(/[: ]q$/m);
  return [...(await term.text()).matchAll(/^read \d+ at (\d+): (.*)$/gm)].map(([, at, events]) => ({ at: Number(at), events: events.split(" ").filter((e) => e !== "q") })).filter((read) => read.events.length);
};

test("each click of a double click is its own write, 50ms after the last one's release", async () => {
  const term = launch(["node", path.join(fixtures, "mouse-reads.mjs")], { artifacts: out });
  let elapsed = 0;
  const reads = await mouseReads(term, async () => {
    const started = Date.now();
    await term.click({ col: 3, row: 2 }, { count: 2 });
    elapsed = Date.now() - started;
  });
  assert.deepEqual(reads.flatMap((read) => read.events), ["press0", "release0", "press0", "release0"]);
  // The engine's unit tests check the exact gaps; a program that reads late could shorten any gap measured here.
  const second = reads.findIndex((read, i) => reads.slice(0, i + 1).flatMap((r) => r.events).length > 2);
  assert.ok(second > 0, `the first read holds only the first click: ${JSON.stringify(reads)}`);
  assert.ok(elapsed >= 55, `click resolved after ${elapsed}ms`);
  await term.close();
});

test("file dialogs: an osascript loop over several chosen files prints each path on its own line", async () => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(out, "several-")));
  for (const name of ["a b.txt", "c.txt"]) fs.writeFileSync(path.join(dir, name), "");
  const script = `set picked to choose file with multiple selections allowed\nset out to ""\nrepeat with f in picked\nset out to out & POSIX path of f & linefeed\nend repeat\nreturn out`;
  const term = launch(["sh", "-c", 'osascript -e "$1"; echo "rc=$?"; exec cat', "sh", script], { artifacts: out, cols: 200, rows: 8 });
  const dialog = await term.fileDialog();
  assert.equal(dialog.multiple, true);
  await dialog.choose([path.join(dir, "a b.txt"), path.join(dir, "c.txt")]);
  await expect(term).toHaveText(`${dir}/a b.txt\n${dir}/c.txt\n\nrc=0`);
  await term.close();
});

test("file dialogs: osascript, zenity and kdialog come to the test, and everything else goes to the real tool", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-dialogs-"));
  fs.mkdirSync(path.join(dir, "fonts"));
  fs.mkdirSync(path.join(dir, "other"));
  for (const name of ["Zork.ttf", "Inter.otf"]) fs.writeFileSync(path.join(dir, "fonts", name), "");
  const real = fs.realpathSync(dir);
  const commands = [
    ["osascript", "-e", `POSIX path of (choose file with prompt "Add a font" of type {"public.font"} default location "${dir}/fonts")`],
    ["zenity", "--file-selection", "--directory", "--multiple", "--separator=:", "--title", "Folders"],
    ["kdialog", "--getopenfilename", dir, "*.ttf *.otf|Fonts"],
    ["osascript", "-e", "choose folder"],
    ["osascript", "-e", "return 6 * 7"],
  ];
  const term = launch(["node", path.join(fixtures, "dialogs.mjs"), JSON.stringify(commands)], { artifacts: out, cwd: dir, env: { HOME: dir }, cols: 300 });
  const first = await term.fileDialog();
  assert.deepEqual({ ...first, choose: undefined, cancel: undefined }, { id: 1, kind: "open", tool: "osascript", types: ["public.font"], multiple: false, prompt: "Add a font", folder: path.join(dir, "fonts"), choose: undefined, cancel: undefined });
  assert.equal(await term.fileDialog().then((d) => d.id), 1, "the dialog stays open until it is answered");
  await assert.rejects(first.choose([path.join(dir, "fonts/Zork.ttf"), path.join(dir, "fonts/Inter.otf")]), /takes one path/);
  await assert.rejects(first.choose(path.join(dir, "fonts")), /is a folder/);
  await assert.rejects(first.choose(path.join(dir, "fonts/nope.ttf")), /no such file or folder/);
  await first.choose(path.relative(process.cwd(), path.join(dir, "fonts", "Zork.ttf")));
  await assert.rejects(first.cancel(), /file dialog 1 is closed/);
  await expect(term).toHaveText(`#0 rc=0 out="${real}/fonts/Zork.ttf\\n"`);

  const folders = await term.fileDialog();
  assert.deepEqual([folders.kind, folders.tool, folders.multiple, folders.prompt, folders.folder], ["folder", "zenity", true, "Folders", dir]);
  await assert.rejects(folders.choose(path.join(dir, "fonts/Zork.ttf")), /not a folder/);
  await folders.choose([path.join(dir, "fonts"), path.join(dir, "other")]);
  await expect(term).toHaveText(`#1 rc=0 out="${dir}/fonts:${dir}/other\\n"`);

  const kde = await term.fileDialog();
  assert.deepEqual([kde.tool, kde.types, kde.prompt, kde.folder], ["kdialog", ["*.ttf", "*.otf"], null, dir]);
  await kde.cancel();
  await expect(term).toHaveText(`#2 rc=1 out="" err=""`);

  await (await term.fileDialog()).cancel();
  await expect(term).toHaveText(`#3 rc=1 out="" err="0:13: execution error: User canceled. (-128)"`);
  if (process.platform === "darwin") await expect(term).toHaveText(`#4 rc=0 out="42\\n"`);
  else await expect(term).toHaveText(`#4 rc=127 out="" err="osascript: command not found"`);
  await expect(term).toHaveText("done");
  await assert.rejects(term.fileDialog({ timeout: 100 }), /timed out after \d+ms waiting for a file dialog to open/);
  await term.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test("file dialogs: tell blocks are answered, and a file dialog the stand-in can't answer fails loudly instead of reaching the desktop", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-dialogs-"));
  const real = fs.realpathSync(dir);
  fs.writeFileSync(path.join(dir, "Zork.ttf"), "");
  fs.mkdirSync(path.join(dir, "bin"));
  // Stand-ins for the real tools that record being run; on macOS the sandbox also keeps /usr/bin/osascript from running.
  for (const tool of ["osascript", "zenity", "kdialog"]) fs.writeFileSync(path.join(dir, "bin", tool), `#!/bin/sh\necho "${tool} $*" >>${dir}/ran\necho real ${tool}\n`, { mode: 0o755 });
  const issue = `tell application (path to frontmost application as text)\n  set picked to choose file of type {"public.font"}\nend tell\nreturn POSIX path of picked`;
  const commands = [
    ["osascript", "-e", issue],
    ["osascript", "-e", "tell (path to frontmost application) to activate", "-e", "POSIX path of (choose folder)"],
    ["sh", "-c", `printf '%s\\n' 'tell app id "com.apple.Terminal"' 'return POSIX path of (choose file)' 'end tell' | osascript`],
    ["osascript", "-e", "choose file name"],
    ["osascript", "-e", "try", "-e", "choose file", "-e", "end try"],
    ["zenity", "--file-selection", "--save"],
    ["kdialog", "--getsavefilename", dir],
    ["zenity", "--info", "--text=hi"],
  ];
  const program = ["node", path.join(fixtures, "dialogs.mjs"), JSON.stringify(commands)];
  const sandbox = ["sandbox-exec", "-p", `(version 1)(allow default)(deny process-exec (literal "/usr/bin/osascript"))`];
  const term = launch(process.platform === "darwin" ? [...sandbox, ...program] : program, { artifacts: out, cwd: dir, env: { HOME: dir, PATH: `${dir}/bin:${process.env.PATH}` }, cols: 300 });
  const issued = await term.fileDialog();
  assert.deepEqual([issued.tool, issued.kind, issued.types], ["osascript", "open", ["public.font"]]);
  await issued.choose(path.join(dir, "Zork.ttf"));
  await expect(term).toHaveText(`#0 rc=0 out="${real}/Zork.ttf\\n"`);
  await (await term.fileDialog()).choose(dir);
  await expect(term).toHaveText(`#1 rc=0 out="${real}/\\n"`);
  await (await term.fileDialog()).choose(path.join(dir, "Zork.ttf"));
  await expect(term).toHaveText(`#2 rc=0 out="${real}/Zork.ttf\\n"`);
  await assert.rejects(term.fileDialog(), { message: "unsupported choose file name script: choose file name" });
  await assert.rejects(term.fileDialog(), { message: "unsupported choose file script: try" });
  await assert.rejects(term.fileDialog(), { message: "unsupported zenity --file-selection option: --save" });
  await assert.rejects(term.fileDialog(), { message: "unsupported kdialog option: --getsavefilename" });
  await expect(term).toHaveText(`#3 rc=1 out="" err="testingterm: unsupported choose file name script: choose file name"`);
  await expect(term).toHaveText(`#4 rc=1 out="" err="testingterm: unsupported choose file script: try"`);
  await expect(term).toHaveText(`#5 rc=1 out="" err="testingterm: unsupported zenity --file-selection option: --save"`);
  await expect(term).toHaveText(`#6 rc=1 out="" err="testingterm: unsupported kdialog option: --getsavefilename"`);
  await expect(term).toHaveText(`#7 rc=0 out="real zenity\\n"`);
  assert.equal(fs.readFileSync(path.join(dir, "ran"), "utf8"), "zenity --info --text=hi\n", "only the call without a file dialog reaches the real tool");
  await assert.rejects(term.fileDialog({ timeout: 100 }), /timed out after \d+ms waiting for a file dialog to open/);
  await term.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test("file dialogs: the program's exit cancels an open dialog, and $TESTINGTERM_FILE_PICKER holds the stand-ins", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-dialogs-"));
  const result = path.join(dir, "result");
  // A background job ignores the hangup the session gets when its leader exits, so only the terminal's cancel ends it.
  const script = `trap '' HUP; "$TESTINGTERM_FILE_PICKER/osascript" -e 'choose file' >${result}.tmp 2>&1; echo "rc=$?" >>${result}.tmp; mv ${result}.tmp ${result}`;
  const term = launch(["sh", "-c", `(${script}) & sleep 0.2; echo bye`], { artifacts: out });
  await term.fileDialog();
  await term.waitForExit();
  for (let i = 0; i < 100 && !fs.existsSync(result); i++) await new Promise((r) => setTimeout(r, 50));
  assert.equal(fs.readFileSync(result, "utf8"), "0:11: execution error: User canceled. (-128)\nrc=1\n");
  await term.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test("file dialogs: a recorded choose plays out in the video before it resolves", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-dialogs-"));
  fs.writeFileSync(path.join(dir, "Zork.ttf"), "");
  const video = path.join(out, "dialog.mp4");
  const term = launch(["sh", "-c", "zenity --file-selection; sleep 5"], { artifacts: out, cwd: dir, record: video });
  const dialog = await term.fileDialog();
  const started = Date.now();
  await dialog.choose(path.join(dir, "Zork.ttf"));
  assert.ok(Date.now() - started >= 600, "a recorded choose plays out before it resolves");
  await expect(term).toHaveText("Zork.ttf");
  const shot = await term.pixels();
  await term.close();
  assert.ok(fs.statSync(video).size > 0);
  assert.ok(shot.width > 0);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("file dialogs: zenity's --timeout ends an unanswered dialog, and a tool found through an empty PATH entry runs", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-dialogs-"));
  fs.writeFileSync(path.join(dir, "zenity"), "#!/bin/sh\necho local zenity \"$@\"\n", { mode: 0o755 });
  const commands = [["zenity", "--file-selection", "--timeout=1"], ["zenity", "--info", "--text=hi"]];
  const term = launch([process.execPath, path.join(fixtures, "dialogs.mjs"), JSON.stringify(commands)], { artifacts: out, cwd: dir, env: { PATH: ":/usr/bin:/bin" }, cols: 200 });
  const dialog = await term.fileDialog();
  assert.equal(dialog.tool, "zenity");
  await expect(term).toHaveText(`#0 rc=5 out="" err=""`);
  await expect(term).toHaveText(`#1 rc=0 out="local zenity --info --text=hi\\n"`);
  await assert.rejects(dialog.choose(path.join(dir, "zenity")), /file dialog 1 is closed/);
  await term.close();
  fs.rmSync(dir, { recursive: true, force: true });
});
