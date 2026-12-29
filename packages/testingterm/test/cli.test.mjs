import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";

import { mp4 } from "./mp4.mjs";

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

test("click --double sends each click as its own write", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "mouse-reads.mjs");
  const id = tt("new", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "ready");
    assert.match(tt("click", "--double", "--cell", "3", "2"), /clicked cell 3,2/);
    tt("type", "q");
    tt("wait", "--text", " q");
    const reads = [...tt("screen").matchAll(/^read \d+ at (\d+): (.*)$/gm)].map(([, at, events]) => ({ at: Number(at), events: events.trim().split(" ").filter((e) => e !== "q") })).filter((read) => read.events.length);
    assert.deepEqual(reads.flatMap((read) => read.events), ["press0", "release0", "press0", "release0"]);
    const second = reads.findIndex((read, i) => reads.slice(0, i + 1).flatMap((r) => r.events).length > 2);
    assert.ok(second > 0, JSON.stringify(reads));
  } finally {
    tt("close", "--id", id);
  }
});

test("profile stop prints the program's and the terminal's averages", () => {
  const id = tt("new", "--", "node", menu).split("\n")[0].trim();
  try {
    tt("wait", "--text", "demo menu");
    const file = path.join(state, "cli.profile.json");
    tt("profile", "start", file);
    tt("press", "Down");
    tt("wait", "--stable", "100");
    const stopped = tt("profile", "stop");
    assert.match(stopped, /^program and its child processes, on average: [\d.]+% cpu, [\d.]+ MB rss/m);
    assert.match(stopped, /^terminal, on average: [\d.]+% cpu, [\d.]+ MB rss \(max [\d.]+ MB\).*; [\d.]+ ms taking in [1-9]\d* output batch(es)?, [\d.]+ ms of it parsing$/m);
    assert.ok(JSON.parse(fs.readFileSync(file, "utf8")).metadata.summary.terminal.output_batches > 0);
  } finally {
    tt("close", "--id", id);
  }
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

test("press --down holds a key across commands until --up", () => {
  const id = tt("new", "--", "sh", "-c", "stty raw -echo; printf 'ready\\r\\n'; exec cat -v").split("\n")[0].trim();
  try {
    tt("wait", "--text", "ready");
    tt("press", "shift", "--down");
    tt("press", "a");
    tt("press", "shift", "--up");
    tt("press", "a");
    tt("wait", "--text", "Aa");
    assert.match(ttStatus("press", "shift", "--up").stderr, /not held down/);
    assert.equal(ttStatus("press", "a", "--down", "--up").status, 2);
    assert.equal(ttStatus("press", "a", "b", "--down").status, 2);
  } finally {
    tt("close", "--id", id);
  }
});

test("output-delay holds output back until 0 catches up", () => {
  const id = tt("new", "--output-delay", "600000", "--", "sh", "-c", "printf ready; exec cat").split("\n")[0].trim();
  try {
    assert.doesNotMatch(tt("screen"), /ready/);
    tt("output-delay", "0");
    tt("wait", "--text", "ready");
    assert.equal(ttStatus("output-delay").status, 2);
    assert.equal(ttStatus("output-delay", "soon").status, 2);
  } finally {
    tt("close", "--id", id);
  }
});

test("compose shows uncommitted text in the screen header and --json, press sends nothing during it, --end ends it", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "prompt.mjs");
  const id = tt("new", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "Enter sends");
    tt("compose", "にほんご");
    assert.match(tt("screen"), /composing "にほんご" at 2,1/);
    assert.deepEqual(JSON.parse(tt("screen", "--json")).composition, { col: 2, row: 1, text: "にほんご", width: 8 });
    tt("press", "Enter");
    tt("compose", "--end");
    tt("type", "ok\\n");
    tt("wait", "--text", "sent: ok");
    assert.doesNotMatch(tt("screen"), /composing|sent: \n/);
    assert.equal(ttStatus("compose").status, 2);
  } finally {
    tt("close", "--id", id);
  }
});

test("status prints the program's OSC 7501 records and every report", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "status.mjs");
  const id = tt("new", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "working 40%");
    assert.equal(tt("status"), '(root)     working  40%  app demo  title "Fix the bug"\nagents/a1  working  app demo\n');
    assert.deepEqual(JSON.parse(tt("status", "--json"))[0], { id: null, state: "working", kind: null, progress: 40, app: "demo", title: "Fix the bug", msg: null });
    tt("press", "n");
    tt("wait", "--text", "Allow ls?");
    assert.match(tt("status"), /^\(root\)     blocked  permission  app demo  msg "Run ls\?"\n/);
    tt("press", "y");
    tt("press", "x");
    tt("wait", "--text", "sent a bad report");
    assert.equal(tt("status"), "(root)  done     app demo\n");
    const reports = tt("status", "--reports").trimEnd().split("\n");
    assert.equal(reports.length, 6);
    assert.match(reports[3], /^\d\d:\d\d:\d\d\.\d{3}  cleared   agents\/a1  clear$/);
    assert.match(reports[5], /^\d\d:\d\d:\d\d\.\d{3}  ignored   "state=busy"  · unknown state: busy$/);
    assert.equal(JSON.parse(tt("status", "--reports", "--json")).length, 6);
    assert.doesNotMatch(tt("screen", "--json"), /7501|"status"/);
  } finally {
    tt("close", "--id", id);
  }
  const quiet = tt("new", "--", "sh", "-c", "printf '\\033]7501;state=idle\\033\\\\\\033]7501;state=clear\\007\\033]7501;state=busy\\007ready'; sleep 5").split("\n")[0].trim();
  try {
    tt("wait", "--text", "ready");
    const none = ttStatus("status");
    assert.equal(none.status, 1);
    assert.equal(none.stdout, "no status records (the last report was ignored: unknown state: busy)\n");
    assert.equal(ttStatus("status", "--json").stdout.trim(), "[]");
  } finally {
    tt("close", "--id", quiet);
  }
});

test("clipboard --mime --file puts an image on the clipboard, paste sends the paste event, --out saves what the program wrote", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "kitty-clipboard.mjs");
  const id = tt("new", "--", "node", fixture, "--enable").split("\n")[0].trim();
  try {
    tt("wait", "--text", "mode 5522: 1");
    assert.match(tt("screen"), /paste events/);
    const png = path.join(state, "paste.png");
    fs.writeFileSync(png, Buffer.alloc(9000, 3));
    const name = path.join(state, "paste.txt");
    fs.writeFileSync(name, "paste.png");
    tt("clipboard", "--mime", "image/png", "--file", png, "--mime", "text/plain", "--file", name);
    assert.equal(tt("clipboard", "--list"), "image/png 9000\ntext/plain 9\n");
    assert.equal(tt("clipboard").trim(), "paste.png");
    tt("paste");
    tt("wait", "--text", "image/png=9000");
    tt("press", "w");
    tt("wait", "--text", "write DONE");
    const saved = path.join(state, "saved.png");
    tt("clipboard", "--mime", "image/png", "--out", saved);
    assert.deepEqual(fs.readFileSync(saved), Buffer.alloc(10000, 7));
    const missing = ttStatus("clipboard", "--mime", "image/gif", "--out", saved);
    assert.equal(missing.status, 1);
    assert.match(missing.stderr, /the clipboard has no image\/gif \(it has image\/png, text\/plain\)/);
    assert.match(ttStatus("clipboard", "--mime", "image/png").stderr, /--mime needs --file/);
    assert.match(ttStatus("clipboard", "--list", "--mime", "image/png", "--out", saved).stderr, /--list takes no text/);
  } finally {
    tt("close", "--id", id);
  }
});

test("run --video on records the whole test and a startRecording clip next to it", () => {
  const artifacts = path.join(state, "clip-run");
  const clip = path.join(state, "clip-60.mp4");
  const open = path.join(state, "left-running.mp4");
  const ticker = path.join(import.meta.dirname, "fixtures", "ticker.mjs");
  const file = path.join(state, "clip.test.mjs");
  fs.writeFileSync(
    file,
    `import { test } from "testingterm";
test("a 60fps clip inside a run recorded with --video on", async ({ launch }) => {
  const term = launch(["node", ${JSON.stringify(ticker)}], { cols: 20, rows: 3 });
  await term.waitForText("tick");
  await term.startRecording({ path: ${JSON.stringify(clip)}, fps: 60 });
  await new Promise((resolve) => setTimeout(resolve, 300));
  await term.stopRecording();
  await term.startRecording({ path: ${JSON.stringify(open)} });
  await new Promise((resolve) => setTimeout(resolve, 300));
});
`,
  );
  const result = spawnSync(process.execPath, [cli, "run", file, "--video", "on", "--out", artifacts, "--json"], { env, encoding: "utf8" });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  const [{ artifacts: files }] = JSON.parse(result.stdout).tests;
  const video = files.find((file) => file.endsWith(".mp4") && file !== clip && file !== open);
  assert.ok(files.includes(clip) && files.includes(open), files.join("\n"));
  assert.ok(mp4(open).samples > 0);
  assert.equal(mp4(clip).timescale, 60);
  assert.equal(mp4(video).timescale, 30);
  assert.ok(mp4(video).durationMs > mp4(clip).durationMs + 200);
});

test("run --video retain-on-failure keeps the whole video of a failed test and nothing of a passed one", () => {
  const artifacts = path.join(state, "retain-run");
  const ticker = path.join(import.meta.dirname, "fixtures", "ticker.mjs");
  const file = path.join(state, "retain.test.mjs");
  fs.writeFileSync(
    file,
    `import { test, expect } from "testingterm";
test("ticks", async ({ launch }) => {
  const term = launch(["node", ${JSON.stringify(ticker)}], { cols: 20, rows: 3, name: "ticker" });
  await term.waitForText("tick");
  await new Promise((resolve) => setTimeout(resolve, 1000));
  if (process.env.FAIL) await expect(term).toHaveText("never", { timeout: 100 });
});
`,
  );
  const run = (fail) => spawnSync(process.execPath, [cli, "run", file, "--video", "retain-on-failure", "--out", artifacts, "--json"], { env: { ...env, FAIL: fail }, encoding: "utf8" });
  const videos = () => fs.readdirSync(artifacts, { recursive: true }).filter((name) => name.endsWith(".mp4"));
  const failed = run("1");
  assert.equal(failed.status, 1, failed.stdout + failed.stderr);
  const [{ artifacts: files }] = JSON.parse(failed.stdout).tests;
  const video = mp4(files.find((name) => name.endsWith(".mp4")));
  assert.ok(video.durationMs > 1000, `${video.durationMs}ms`);
  assert.ok(video.samples > 5, `${video.samples} frames`);
  for (const old of videos()) fs.rmSync(path.join(artifacts, old));
  const passed = run("");
  assert.equal(passed.status, 0, passed.stdout + passed.stderr);
  assert.deepEqual(videos(), []);
  assert.deepEqual(JSON.parse(passed.stdout).tests[0].artifacts.filter((name) => name.endsWith(".mp4")), []);
});

test("record start and stop take a file, and several recordings run at once", () => {
  const ticker = path.join(import.meta.dirname, "fixtures", "ticker.mjs");
  const id = tt("new", "--record", "--size", "20x3", "--", "node", ticker).split("\n")[0].trim();
  const [fast, slow, open] = ["fast.mp4", "slow.mp4", "open.mp4"].map((name) => path.join(state, name));
  let closed;
  try {
    tt("wait", "--text", "tick");
    assert.match(tt("record", "start", fast, "--fps", "60"), new RegExp(`recording to ${fast}`));
    tt("record", "start", slow, "--fps", "24");
    assert.match(ttStatus("record", "start", fast).stderr, /already recording to .*fast\.mp4/);
    // An encoder that falls behind on a loaded machine drops frames, which stop reports after the duration.
    assert.match(tt("record", "stop", fast), new RegExp(`^${fast}  \\(\\d+\\.\\ds(, \\d+ frames dropped)?\\)\n$`));
    assert.match(tt("record", "stop"), new RegExp(`^${slow}  `));
    const launchVideo = ttStatus("record", "stop");
    assert.equal(launchVideo.status, 1);
    assert.match(launchVideo.stderr, /the video recorded from launch stops when the terminal closes/);
    tt("record", "start", open);
  } finally {
    closed = tt("close", "--id", id);
  }
  assert.match(closed, new RegExp(`${id}\\.mp4\n${open}\n`));
  assert.deepEqual([fast, slow, open].map((file) => mp4(file).timescale), [60, 24, 30]);
  assert.ok([fast, slow, open].every((file) => mp4(file).samples > 0));
});

test("--xtversion sets the XTVERSION answer, and an empty one means no answer", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "xtversion.mjs");
  for (const [reply, expected] of [["kitty(0.42.1)", 'xtversion: "kitty(0.42.1)"'], ["", "xtversion: none"]]) {
    const id = tt("new", "--xtversion", reply, "--", "node", fixture).split("\n")[0].trim();
    try {
      assert.match(tt("wait", "--id", id, "--text", expected), /^ok after/);
    } finally {
      tt("close", "--id", id);
    }
  }
});

test("program-resume: resume-record shows what the program reported and resume starts it again", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "resume.mjs");
  const argv = [process.execPath, fixture, "--resume"];
  const plain = tt("new", "--isolate", "--", process.execPath, fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "token:none");
    assert.match(ttStatus("resume-record").stderr, /program resume is off/);
    const off = ttStatus("resume");
    assert.equal(off.status, 1);
    assert.match(off.stderr, /program resume is off for terminal/);
    assert.match(tt("ls"), new RegExp(`  ${plain} `));
    tt("wait", "--text", "token:none");
    const file = path.join(state, "instances", `${plain}.json`);
    assert.equal(fs.statSync(file).mode & 0o777, 0o600);
    assert.equal(fs.statSync(path.dirname(file)).mode & 0o777, 0o700);
  } finally {
    tt("close", "--id", plain);
  }
  const id = tt("new", "--enable", "program-resume", "--isolate", "--record", "--name", "counter", "--", process.execPath, fixture).split("\n")[0].trim();
  let resumed;
  try {
    tt("wait", "--text", "token:32:");
    tt("press", "a");
    tt("wait", "--text", "count:1 last:a");
    assert.equal(JSON.stringify(JSON.parse(tt("resume-record", "--json")).argv), JSON.stringify(argv));
    assert.match(tt("resume-record"), new RegExp(`^argv  ${process.execPath}.*resume\\.mjs --resume\ncwd   /`));
    tt("press", "r");
    tt("wait", "--text", "last:r");
    const none = ttStatus("resume-record");
    assert.equal(none.status, 1);
    assert.equal(none.stdout.trim(), "no resume record (the last report was rejected: argv[0] is a relative path: ./run.sh)");
    assert.equal(ttStatus("resume-record", "--json").stdout.trim(), "null");
    const lines = tt("resume-record", "--reports").trim().split("\n");
    assert.equal(lines.length, 3);
    assert.match(lines[0], /^accepted /);
    assert.match(lines[2], /^rejected .*\.\/run\.sh .*· argv\[0\] is a relative path/);
    assert.equal(JSON.parse(tt("resume-record", "--reports", "--json")).length, 3);
    tt("press", "a");
    tt("wait", "--text", "count:2 last:a");
    const output = tt("resume");
    resumed = output.split("\n")[0].trim();
    assert.match(output, new RegExp(`\\nclosed ${id}\\n.*${id}\\.mp4\\n`));
    assert.notEqual(resumed, id);
    assert.doesNotMatch(tt("ls"), new RegExp(`^  ${id} `, "m"));
    tt("wait", "--id", resumed, "--text", "count:2 last:start");
    assert.match(tt("ls"), new RegExp(`  ${resumed}\\s+counter`));
    tt("press", "--id", resumed, "q");
    tt("wait", "--id", resumed, "--exit");
    const cleared = ttStatus("resume", "--id", resumed);
    assert.equal(cleared.status, 1);
    assert.match(cleared.stderr, /no resume record: the last report was cleared/);
    assert.match(tt("ls"), new RegExp(`  ${resumed} `), "a failed resume leaves the terminal open");
  } finally {
    ttStatus("close", "--all");
  }
});

test("a kept HOME goes when its test ends, and a resumed terminal takes it over", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-homes-"));
  const fixture = path.join(import.meta.dirname, "fixtures", "resume.mjs");
  const homes = () => fs.readdirSync(dir).filter((name) => name.startsWith(".home-"));
  fs.writeFileSync(path.join(dir, "homes.test.mjs"), `
import fs from "node:fs";
import net from "node:net";
import { test, expect } from "testingterm";
const options = { artifacts: ${JSON.stringify(dir)}, isolate: true, capabilities: { programResume: true } };
const homes = () => fs.readdirSync(${JSON.stringify(dir)}).filter((name) => name.startsWith(".home-"));
test("keeps", async ({ launch }) => {
  const term = launch([process.execPath, ${JSON.stringify(fixture)}], options);
  await expect(term).toHaveResumeRecord();
  await term.close();
  if (homes().length !== 1) throw new Error("kept " + homes().length);
});
test("cleaned", async ({ launch }) => {
  if (homes().length !== 0) throw new Error("left " + homes().length);
  const term = launch([process.execPath, ${JSON.stringify(fixture)}], options);
  await expect(term).toHaveResumeRecord();
  const resumed = await term.resume();
  await expect(resumed).toHaveText("last:start");
  await resumed.press("q");
  await expect(resumed).toHaveExited();
  await resumed.close();
  if (homes().length !== 0) throw new Error("not released " + homes().length);
});
`);
  const result = ttStatus("run", path.join(dir, "homes.test.mjs"));
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.deepEqual(homes(), []);
});

test("resume refuses a terminal a script started, and exits", () => {
  const instances = path.join(state, "instances");
  fs.mkdirSync(instances, { recursive: true });
  const record = { id: "scrp", name: "script", pid: process.pid, socket: path.join(state, "nothing.sock"), command: [], cwd: state, cols: 100, rows: 30, createdAt: Date.now(), owner: "script", ownerPid: process.pid, artifacts: state, headed: false };
  fs.writeFileSync(path.join(instances, "scrp.json"), JSON.stringify(record));
  try {
    const result = spawnSync(process.execPath, [cli, "resume", "--id", "scrp"], { env, encoding: "utf8", timeout: 5000 });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /was started by a script/);
    assert.ok(fs.existsSync(path.join(instances, "scrp.json")));
  } finally {
    fs.rmSync(path.join(instances, "scrp.json"), { force: true });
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

test("run finds tests in a file inside the package and in the helpers it imports", () => {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-inside-"));
  const result = spawnSync(process.execPath, [cli, "run", path.join(import.meta.dirname, "fixtures", "inside.mjs"), "--json", "--out", out], { env, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  const report = JSON.parse(result.stdout);
  assert.deepEqual(report.tests.map((t) => [t.name, t.status]), [["declared here", "passed"], ["echoes one", "passed"], ["echoes two", "passed"]]);
});

test("verify shows the line that called it, in a file inside the package or in a sibling folder", () => {
  const fixtures = path.join(import.meta.dirname, "fixtures");
  const root = path.join(import.meta.dirname, "..");
  const sibling = fs.mkdtempSync(path.join(root, "..", "testingterm-foo-"));
  try {
    fs.copyFileSync(path.join(fixtures, "fake-agent.mjs"), path.join(sibling, "fake-agent.mjs"));
    const source = fs.readFileSync(path.join(fixtures, "verify-site.mjs"), "utf8");
    fs.writeFileSync(path.join(sibling, "verify-site.mjs"), source.replace('"testingterm"', JSON.stringify(pathToFileURL(path.join(root, "dist", "index.js")).href)));
    const line = source.split("\n").findIndex((text) => text.includes("term.verify(")) + 1;
    for (const dir of [fixtures, fs.realpathSync(sibling)]) {
      const file = path.join(dir, "verify-site.mjs");
      for (const command of [[file], [cli, "run", file, "--out", path.join(state, "verify-site")]]) {
        const prompt = path.join(state, "prompt.txt");
        fs.rmSync(prompt, { force: true });
        const result = spawnSync(process.execPath, command, { env: { ...env, PROMPT_OUT: prompt }, encoding: "utf8" });
        assert.equal(result.status, 0, result.stderr);
        const text = fs.readFileSync(prompt, "utf8");
        const from = text.split("\n").find((row) => row.startsWith("The check comes from "));
        assert.equal(from?.replace(/ \(test ".*"\)/, ""), `The check comes from ${file}:${line}:`, text);
        assert.match(text, new RegExp(`\\n {3}${line} > await term\\.verify\\(`));
      }
    }
  } finally {
    fs.rmSync(sibling, { recursive: true, force: true });
  }
});

test("a test file another test file imports keeps its own tests and test.only", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-imports-"));
  fs.writeFileSync(
    path.join(dir, "a.test.mjs"),
    `import { test } from "testingterm";
import { word } from "./b.test.mjs";
test("a", () => { throw new Error(\`a ran with \${word}\`); });
`,
  );
  fs.writeFileSync(path.join(dir, "b.test.mjs"), `import { test } from "testingterm";\nexport const word = "b";\ntest.only("b", () => {});\ntest("b skipped", () => {});\n`);
  for (const order of [["a.test.mjs", "b.test.mjs"], ["b.test.mjs", "a.test.mjs"]]) {
    for (const workers of ["1", "2"]) {
      const result = spawnSync(process.execPath, [cli, "run", ...order, "--workers", workers, "--json", "--out", path.join(dir, "out")], { env, cwd: dir, encoding: "utf8" });
      assert.equal(result.status, 1, result.stderr);
      const tests = JSON.parse(result.stdout).tests.map((t) => [path.basename(t.file), t.name, t.status]);
      const expected = [["a.test.mjs", "a", "failed"], ["b.test.mjs", "b", "passed"], ["b.test.mjs", "b skipped", "skipped"]];
      assert.deepEqual(tests, order[0] === "a.test.mjs" ? expected : [...expected.slice(1), expected[0]]);
    }
  }
});

test("run fails a file whose tests were declared too late to run, and says how to declare them", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-late-"));
  const echo = `async ({ launch }) => { await expect(launch("echo hi")).toHaveText("hi"); }`;
  fs.writeFileSync(path.join(dir, "timer.test.mjs"), `import { expect, test } from "testingterm";\nsetTimeout(() => test("in a timer", ${echo}));\n`);
  fs.writeFileSync(path.join(dir, "nested.test.mjs"), `import { expect, test } from "testingterm";\ntest("outer", () => { test("inner", ${echo}); });\n`);
  fs.writeFileSync(path.join(dir, "after.test.mjs"), `import { expect, test } from "testingterm";\nsetTimeout(() => test("after the run", ${echo}), 300);\n`);
  fs.writeFileSync(path.join(dir, "lost.mjs"), `import { expect, test } from "testingterm";\nexport const declareLost = () => globalThis[Symbol.for("testingterm")].scopes.exit(() => setTimeout(() => test("lost", ${echo})));\n`);
  fs.writeFileSync(path.join(dir, "lost.test.mjs"), `import { declareLost } from "./lost.mjs";\ndeclareLost();\n`);
  fs.writeFileSync(path.join(dir, "fast.test.mjs"), `import { test } from "testingterm";\ntest("fast", () => {});\nsetTimeout(() => test("in a timer", () => {}));\nsetTimeout(() => test.skip("skipped anyway", () => {}));\n`);
  fs.writeFileSync(path.join(dir, "only.test.mjs"), `import { test } from "testingterm";\ntest.only("only", () => {});\nsetTimeout(() => test("left out by only", () => {}));\n`);
  fs.writeFileSync(path.join(dir, "plain.test.mjs"), `export const plain = true;\n`);
  const run = (...args) => spawnSync(process.execPath, [cli, "run", ...args, "--out", path.join(dir, "out")], { env, cwd: dir, encoding: "utf8" });
  const how = "Call test() at the top level of the test file, or in a helper the file calls at its top level.";

  const timer = run("timer.test.mjs");
  assert.equal(timer.status, 1, timer.stderr);
  assert.equal(timer.stdout.split("\n").slice(0, 2).join("\n").replace(/\(\d+ms\)/, "(Nms)"), `✗ timer.test.mjs (Nms)\n    1 test never ran: "in a timer". test() was called after timer.test.mjs finished loading (in a callback, or inside another test). ${how}`);

  const fast = run("fast.test.mjs", "--json");
  assert.equal(fast.status, 1, fast.stderr);
  const fastTests = JSON.parse(fast.stdout).tests;
  assert.deepEqual(fastTests.map((t) => [t.name, t.status]), [["fast", "passed"], ["fast.test", "failed"]]);
  assert.match(fastTests[1].error, /^1 test never ran: "in a timer"\./);

  const only = run("only.test.mjs", "--json");
  assert.equal(only.status, 0, only.stdout);
  assert.deepEqual(JSON.parse(only.stdout).tests.map((t) => [t.name, t.status]), [["only", "passed"]]);

  const report = JSON.parse(run("nested.test.mjs", "timer.test.mjs", "lost.test.mjs", "plain.test.mjs", "--json").stdout);
  assert.deepEqual(report.tests.map((t) => [path.basename(t.file), t.name, t.status]), [
    ["nested.test.mjs", "outer", "passed"],
    ["nested.test.mjs", "nested.test", "failed"],
    ["timer.test.mjs", "timer.test", "failed"],
    ["lost.test.mjs", "lost.test", "passed"],
    ["plain.test.mjs", "plain.test", "passed"],
    ["unknown", "tests without a file", "failed"],
  ]);
  assert.match(report.tests[1].error, /^1 test never ran: "inner"\. test\(\) was called after nested\.test\.mjs finished loading/);
  assert.match(report.tests[5].error, /^1 test never ran: "lost"\. testingterm run could not tell which test file called test\(\)\./);

  const after = run("after.test.mjs");
  assert.equal(after.status, 1);
  assert.match(after.stdout, /✓ after\.test\.mjs/);
  assert.equal(after.stderr, `testingterm: 1 test never ran: "after the run". test() was called after the run finished. ${how}\n`);
});

test("run shares tests with another version of testingterm in node_modules and says so once", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-copies-"));
  const copy = path.join(dir, "node_modules", "testingterm");
  const root = path.join(import.meta.dirname, "..");
  fs.cpSync(path.join(root, "dist"), path.join(copy, "dist"), { recursive: true });
  const manifest = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  fs.writeFileSync(path.join(copy, "package.json"), JSON.stringify({ ...manifest, version: "0.0.0-other" }));
  const body = `
test("echo", async ({ launch }) => {
  const term = launch("echo copied");
  await expect(term).toHaveText("copied");
  await expect(term.getByText("copied")).toBeVisible();
});
`;
  fs.writeFileSync(path.join(dir, "bare.test.mjs"), `import { test, expect } from "testingterm";\n${body}`);
  fs.writeFileSync(path.join(dir, "path.test.mjs"), `import { test, expect } from "./node_modules/testingterm/dist/index.js";\n${body}`);
  const run = (...files) => spawnSync(process.execPath, [cli, "run", ...files, "--json", "--out", path.join(dir, "out")], { env, cwd: dir, encoding: "utf8" });

  const bare = run("bare.test.mjs");
  assert.equal(bare.status, 0, bare.stderr);
  assert.deepEqual(JSON.parse(bare.stdout).tests.map((t) => [t.name, t.status]), [["echo", "passed"]]);
  assert.equal(bare.stderr, `testingterm: ran tests with testingterm ${manifest.version} (${fs.realpathSync(root)}), not the 0.0.0-other they would import (${fs.realpathSync(copy)})\n`);

  const loaded = run("path.test.mjs");
  assert.equal(loaded.status, 0, loaded.stderr);
  assert.deepEqual(JSON.parse(loaded.stdout).tests.map((t) => [t.name, t.status]), [["echo", "passed"]]);
  assert.equal(loaded.stderr.trim().split("\n").length, 1, loaded.stderr);
  assert.match(loaded.stderr, /^testingterm: two versions are loaded, .*0\.0\.0-other/);

  const both = run("bare.test.mjs", "path.test.mjs");
  assert.equal(both.status, 0, both.stderr);
  assert.equal(JSON.parse(both.stdout).tests.length, 2);
  assert.equal(both.stderr.trim().split("\n").length, 1, both.stderr);
});

test("run gives each file the process.argv node would: its own path, then the arguments after --", () => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-argv-")));
  const argv = "JSON.stringify(process.argv.slice(1))";
  fs.writeFileSync(path.join(dir, "script.mjs"), `console.log(${argv});\n`);
  // Two files whose reads interleave: while fast waits, slow loads and its test runs.
  fs.writeFileSync(
    path.join(dir, "slow.mjs"),
    `import { test } from "testingterm";\nawait new Promise((r) => setTimeout(r, 50));\nconsole.log("load", ${argv});\ntest("t", () => console.log("test", ${argv}));\n`,
  );
  fs.writeFileSync(path.join(dir, "fast.mjs"), `console.log("load", ${argv});\nawait new Promise((r) => setTimeout(r, 100));\nconsole.log("after", ${argv});\n`);
  fs.writeFileSync(path.join(dir, "named.mjs"), `import { argv } from "node:process";\nconsole.log("named", JSON.stringify(argv.slice(1)));\n`);
  fs.symlinkSync(path.join(dir, "script.mjs"), path.join(dir, "link.mjs"));
  const run = (...args) => {
    const result = spawnSync(process.execPath, [cli, "run", "--workers", "2", ...args], { env, cwd: dir, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.split("\n").filter((line) => line.includes("["));
  };
  const file = (name) => path.join(dir, name);
  assert.deepEqual(run("script.mjs", "--", "a", "b"), [JSON.stringify([file("script.mjs"), "a", "b"])]);
  assert.deepEqual(run("script.mjs"), [JSON.stringify([file("script.mjs")])]);
  assert.deepEqual(run("script.mjs", "--", "--help", "--id", "x", "-e"), [JSON.stringify([file("script.mjs"), "--help", "--id", "x", "-e"])]);
  assert.deepEqual(run("slow.mjs", "fast.mjs", "--", "a b").sort(), [
    `after ${JSON.stringify([file("fast.mjs"), "a b"])}`,
    `load ${JSON.stringify([file("fast.mjs"), "a b"])}`,
    `load ${JSON.stringify([file("slow.mjs"), "a b"])}`,
    `test ${JSON.stringify([file("slow.mjs"), "a b"])}`,
  ]);
  assert.deepEqual(run("link.mjs", "--", "a"), [JSON.stringify([file("link.mjs"), "a"])]);
  assert.deepEqual(run("named.mjs", "--", "a"), [`named ${JSON.stringify([file("named.mjs"), "a"])}`]);
  fs.copyFileSync(path.join(dir, "named.mjs"), path.join(dir, "named2.mjs"));
  fs.writeFileSync(path.join(dir, "required.cjs"), `const p = require("node:process");\nconsole.log("required", p === process, ${argv});\n`);
  assert.deepEqual(run("named.mjs", "named2.mjs", "required.cjs", "--", "a").sort(), [
    `named ${JSON.stringify([file("named.mjs"), "a"])}`,
    `named ${JSON.stringify([file("named2.mjs"), "a"])}`,
    `required true ${JSON.stringify([file("required.cjs"), "a"])}`,
  ]);
  fs.writeFileSync(path.join(dir, "helper.mjs"), `export const who = () => process.argv[1];\n`);
  for (const name of ["ha.mjs", "hb.mjs"]) fs.writeFileSync(path.join(dir, name), `import { who } from "./helper.mjs";\nconsole.log("[helper]", who());\n`);
  assert.deepEqual(run("ha.mjs", "hb.mjs").sort(), [`[helper] ${file("ha.mjs")}`, `[helper] ${file("hb.mjs")}`]);
  const inline = run("-e", `console.log(${argv})`, "--", "a");
  assert.match(inline[0], /^\["[^"]*eval-\d+\.mjs","a"\]$/);
});

// Reads the first chunk of the CLI's stdout and then closes it, the way `| head -1` does.
async function readFirstChunkThenClose(...args) {
  const child = spawn(process.execPath, [cli, ...args], { env, stdio: ["ignore", "pipe", "pipe"] });
  let stderr = "";
  child.stderr.setEncoding("utf8").on("data", (chunk) => (stderr += chunk));
  const [first] = await once(child.stdout, "data");
  child.stdout.destroy();
  const [code] = await once(child, "close");
  return { first: String(first), stderr, code };
}

test("output piped into a reader that goes away ends quietly with status 141, after run's terminals have written their videos", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-pipe-"));
  try {
    const file = path.join(dir, "slow.test.mjs");
    fs.writeFileSync(
      file,
      `import { test } from "testingterm";
test("one", async ({ launch }) => {
  await launch(["echo", "one"]).waitForText("one");
});
test("two", async ({ launch }) => {
  const t = launch(["sh", "-c", "echo two; sleep 5"]);
  await t.waitForText("two");
  await new Promise((resolve) => setTimeout(resolve, 500));
  console.log("two is still recording");
  await new Promise((resolve) => setTimeout(resolve, 5000));
});
`,
    );
    const out = path.join(dir, "out");
    const run = await readFirstChunkThenClose("run", "--workers", "1", "--video", "on", "--out", out, file);
    assert.match(run.first, /✓ .*slow\.test\.mjs › one/);
    assert.equal(run.stderr, "");
    assert.equal(run.code, 141);
    // "two" was recording when its console.log found the reader gone; its video is finished by the time run exits.
    for (const name of ["one", "two"]) {
      const [video] = fs.globSync(path.join(out, "**", `*-${name}`, "*.mp4"));
      assert.ok(mp4(video).samples > 0, name);
    }

    const id = tt("new", "--size", "250x30", "--", "sh", "-c", "seq -f '%0240g' 1 4000; echo finished").split("\n")[0].trim();
    try {
      tt("wait", "--id", id, "--text", "finished");
      const scrollback = await readFirstChunkThenClose("scrollback", "--id", id);
      assert.equal(scrollback.stderr, "");
      assert.equal(scrollback.code, 141);
    } finally {
      tt("close", "--id", id);
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// On macOS, Node's piped stdio is a socketpair, and a write racing the reader's close can fail with ENOTCONN instead of
// EPIPE. A listening (never connected) unix socket fails every write with ENOTCONN, so it stands in for that race.
test("output to a socket that reports ENOTCONN ends quietly with status 141, like EPIPE", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-sock-"));
  const server = net.createServer().listen(path.join(dir, "s"));
  try {
    await once(server, "listening");
    const socket = server._handle.fd;
    const stdout = spawnSync(process.execPath, [cli, "--version"], { env, encoding: "utf8", stdio: ["ignore", socket, "pipe"] });
    assert.equal(stdout.stderr, "");
    assert.equal(stdout.status, 141);
    const stderr = spawnSync(process.execPath, [cli, "no-such-command"], { env, encoding: "utf8", stdio: ["ignore", "pipe", socket] });
    assert.equal(stderr.stdout, "");
    assert.equal(stderr.status, 141);
  } finally {
    server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("run -e evaluates inline code", () => {
  const output = tt("run", "-e", 'const t = launch("echo inline"); await expect(t).toHaveText("inline"); await t.screenshot();');
  assert.match(output, /1 passed/);
  assert.match(output, /\.png/);
});

test("frames start and stop print every frame", () => {
  const glitch = path.join(import.meta.dirname, "fixtures", "glitch.mjs");
  const id = tt("new", "--size", "40x5", "--", "node", glitch).split("\n")[0].trim();
  try {
    tt("wait", "--text", "row: ok");
    assert.match(tt("frames", "start"), /capturing frames/);
    assert.equal(ttStatus("frames", "start").status, 1);
    tt("type", "a");
    tt("wait", "--text", "row: ok a");
    assert.match(tt("frames", "stop"), /^--- frame 1 \+\d+ms\nrow: WRAPPED\n--- frame 2 \+\d+ms\nrow: ok a\n$/);
    tt("frames", "start", "--max", "5");
    tt("type", "b");
    tt("wait", "--text", "row: ok b");
    const frames = JSON.parse(tt("frames", "stop", "--json"));
    assert.deepEqual(frames.map((frame) => frame.text), ["row: WRAPPED", "row: ok b"]);
    assert.equal(frames[1].screen.lines[0], "row: ok b");
    assert.equal(ttStatus("frames", "stop").status, 1);
  } finally {
    tt("close", "--id", id);
  }
});

test("drag spreads its moves over --duration", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "drag.mjs");
  const id = tt("new", "--size", "100x6", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "drag me");
    const started = Date.now();
    tt("drag", "--cell", "2", "2", "60", "4", "--steps", "8", "--duration", "200");
    tt("wait", "--text", "moves 8");
    const [, pressed, arrived, up] = tt("screen").match(/arrived (\d+) (\S+) up (\d+)/);
    // Move i is due 25ms * i after the drag started; on a busy machine it can arrive late, but never early.
    arrived.split(",").forEach((offset, i) => assert.ok(Number(pressed) + Number(offset) >= started + 25 * (i + 1), `move ${i + 1} arrived ${Number(pressed) + Number(offset) - started}ms after the drag started`));
    assert.ok(Number(pressed) + Number(up) >= started + 200, `the release arrived ${Number(pressed) + Number(up) - started}ms after the drag started`);
    assert.equal(ttStatus("drag", "2", "2", "6", "4", "--steps", "0").status, 1);
  } finally {
    tt("close", "--id", id);
  }
});

test("killing a long drag stops it, releases the button and lets later input through at once", async () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "drag.mjs");
  const id = tt("new", "--size", "100x6", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "drag me");
    const drag = spawn(process.execPath, [cli, "drag", "--cell", "2", "2", "60", "4", "--steps", "10000", "--duration", "600000"], { env, stdio: "ignore" });
    tt("wait", "--text", "button held");
    drag.kill("SIGINT");
    await once(drag, "exit");
    const started = performance.now();
    const press = spawnSync(process.execPath, [cli, "press", "x"], { env, timeout: 2000 });
    const took = performance.now() - started;
    assert.ok(press.status === 0 && took < 2000, `press took ${Math.round(took)}ms and exited ${press.status ?? press.signal}`);
    tt("wait", "--text", "key x", "--timeout", "2000");
    assert.match(tt("screen"), /moves \d+ took \d+ from 3,3 to \d+,3/);
  } finally {
    tt("close", "--id", id);
  }
});

test("a command waiting on an engine that crashes fails with the engine's own error", () => {
  const crashing = { ...env, TESTINGTERM_ENGINE: path.join(import.meta.dirname, "fixtures", "panicking-engine.mjs") };
  const id = execFileSync(process.execPath, [cli, "new", "--", "true"], { env: crashing, encoding: "utf8" }).split("\n")[0].trim();
  try {
    const pressed = ttStatus("press", "--id", id, "x");
    assert.equal(pressed.status, 1);
    assert.equal(pressed.stderr, "testingterm press: the terminal stopped: the pty went away\n");
  } finally {
    ttStatus("close", "--id", id);
  }
});

test("a closed terminal leaves no log, and new deletes day-old logs of terminals that are gone", () => {
  const own = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-logs-"));
  const ownEnv = { ...env, TESTINGTERM_STATE_DIR: own };
  const logs = path.join(own, "logs");
  fs.mkdirSync(logs);
  fs.mkdirSync(path.join(own, "instances"));
  const dayOld = new Date(Date.now() - 25 * 60 * 60 * 1000);
  for (let i = 0; i < 20; i++) {
    fs.writeFileSync(path.join(logs, `old${i}.log`), "");
    fs.utimesSync(path.join(logs, `old${i}.log`), dayOld, dayOld);
  }
  fs.writeFileSync(path.join(logs, "fresh.log"), "testingterm-engine: crashed a minute ago\n");
  fs.writeFileSync(path.join(logs, "live.log"), "");
  fs.utimesSync(path.join(logs, "live.log"), dayOld, dayOld);
  fs.writeFileSync(path.join(own, "instances", "live.json"), JSON.stringify({ id: "live", pid: process.pid, owner: "cli" }));
  fs.writeFileSync(path.join(logs, "dead.log"), "testingterm-engine: crashed after a quiet day\n");
  fs.utimesSync(path.join(logs, "dead.log"), dayOld, dayOld);
  fs.writeFileSync(path.join(own, "instances", "dead.json"), JSON.stringify({ id: "dead", pid: 2 ** 31 - 1, owner: "cli" }));
  const run = (...args) => execFileSync(process.execPath, [cli, ...args], { env: ownEnv, encoding: "utf8" });
  const id = run("new", "--", "sh", "-c", "echo hi; sleep 100").split("\n")[0].trim();
  try {
    assert.ok(fs.existsSync(path.join(logs, `${id}.log`)));
  } finally {
    run("close", "--id", id);
  }
  // A terminal found gone keeps its log for a day from then, however long ago the log was last written.
  assert.deepEqual(fs.readdirSync(logs).sort(), ["dead.log", "fresh.log", "live.log"]);
  assert.ok(Date.now() - fs.statSync(path.join(logs, "dead.log")).mtimeMs < 60_000);
  assert.deepEqual(fs.readdirSync(path.join(own, "instances")), ["live.json"]);
  fs.rmSync(own, { recursive: true, force: true });
});

test("new stops an engine that never says it is listening, and says why it did not start", () => {
  const pidFile = path.join(state, "silent.pid");
  const sockets = fs.mkdtempSync(path.join(os.tmpdir(), "tt-sock-"));
  const silent = { ...env, TESTINGTERM_ENGINE: path.join(import.meta.dirname, "fixtures", "silent-engine.mjs"), TESTINGTERM_SOCKETS_DIR: sockets, PID_OUT: pidFile };
  const started = spawnSync(process.execPath, [cli, "new", "--", "true"], { env: silent, encoding: "utf8" });
  assert.equal(started.status, 1);
  assert.equal(started.stderr, "testingterm new: the terminal did not start within 5 seconds: testingterm-engine: stuck before listening\n");
  assert.throws(() => process.kill(Number(fs.readFileSync(pidFile, "utf8")), 0), { code: "ESRCH" });
  assert.deepEqual(fs.readdirSync(sockets), []);
  fs.rmSync(sockets, { recursive: true, force: true });
});

test("new exits when the engine never closes its side of the connection", () => {
  const pidFile = path.join(state, "holding.pid");
  const own = fs.mkdtempSync(path.join(os.tmpdir(), "tt-hold-"));
  const holding = { ...env, TESTINGTERM_ENGINE: path.join(import.meta.dirname, "fixtures", "holding-engine.mjs"), TESTINGTERM_SOCKETS_DIR: own, TESTINGTERM_STATE_DIR: path.join(own, "state"), PID_OUT: pidFile };
  try {
    const started = spawnSync(process.execPath, [cli, "new", "--", "true"], { env: holding, encoding: "utf8", timeout: 10_000 });
    assert.equal(started.status, 0, `${started.signal} ${started.stderr}`);
    assert.match(started.stdout, /^\w{4}\n/);
  } finally {
    process.kill(Number(fs.readFileSync(pidFile, "utf8")));
    fs.rmSync(own, { recursive: true, force: true });
  }
});

test("new says why the terminal did not start when its engine fails after the command connected", () => {
  const sockets = fs.mkdtempSync(path.join(os.tmpdir(), "tt-sock-"));
  const failing = { ...env, TESTINGTERM_ENGINE: path.join(import.meta.dirname, "fixtures", "failing-engine.mjs"), TESTINGTERM_SOCKETS_DIR: sockets };
  const started = spawnSync(process.execPath, [cli, "new", "--", "true"], { env: failing, encoding: "utf8" });
  assert.equal(started.stdout, "");
  assert.equal(started.stderr, "testingterm new: the terminal did not start: testingterm-engine: failed to openpty\n");
  assert.equal(started.status, 1);
  assert.deepEqual(fs.readdirSync(sockets), []);
  fs.rmSync(sockets, { recursive: true, force: true });
});

test("type --delay holds later input only between its characters, and not at all once stopped", async () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "keytimes.mjs");
  const id = tt("new", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "ready");
    tt("type", "--delay", "600000", "a");
    const press = spawnSync(process.execPath, [cli, "press", "b"], { env, timeout: 10000 });
    assert.equal(press.status, 0, `press b exited ${press.status ?? press.signal}`);
    tt("wait", "--text", "key b at", "--timeout", "5000");
    const typing = spawn(process.execPath, [cli, "type", "--delay", "600000", "cd"], { env, stdio: "ignore" });
    tt("wait", "--text", "key c at");
    typing.kill("SIGINT");
    await once(typing, "exit");
    const pressed = spawnSync(process.execPath, [cli, "press", "e"], { env, timeout: 10000 });
    assert.equal(pressed.status, 0, `press e exited ${pressed.status ?? pressed.signal}`);
    tt("wait", "--text", "key e at", "--timeout", "5000");
    assert.doesNotMatch(tt("screen"), /key d/);
  } finally {
    tt("close", "--id", id);
  }
});

test("visibility hides and shows the terminal, and new --hidden starts hidden", () => {
  const fixture = path.join(import.meta.dirname, "fixtures", "visibility.mjs");
  const id = tt("new", "--hidden", "--", "node", fixture).split("\n")[0].trim();
  try {
    tt("wait", "--text", "1: HIDDEN");
    assert.equal(JSON.parse(tt("info")).visible, false);
    tt("visibility", "visible");
    tt("wait", "--text", "2: visible");
    tt("visibility", "hidden");
    tt("wait", "--text", "3: HIDDEN");
    assert.equal(JSON.parse(tt("info")).visible, false);
    assert.match(ttStatus("visibility").stderr, /needs visible or hidden/);
    assert.match(ttStatus("visibility", "shown").stderr, /needs visible or hidden/);
  } finally {
    tt("close", "--id", id);
  }
});

test("font-size zooms and prints the new grid and cell size", () => {
  const id = tt("new", "--size", "80x12", "--", "node", path.join(import.meta.dirname, "fixtures", "zoom.mjs")).split("\n")[0].trim();
  try {
    tt("wait", "--text", "#1 ");
    const info = JSON.parse(tt("info"));
    const zoomed = JSON.parse(tt("font-size", "9", "--json"));
    assert.ok(zoomed.cols > 80 && zoomed.rows > 12 && zoomed.cellWidth < info.cellWidth, JSON.stringify(zoomed));
    tt("wait", "--text", `#2 grid ${zoomed.cols}x${zoomed.rows} cell ${zoomed.cellWidth}x${zoomed.cellHeight}`);
    assert.equal(tt("font-size", "13"), `font size 13: 80x12 grid, ${info.cellWidth}x${info.cellHeight}px cells\n`);
    assert.deepEqual([JSON.parse(tt("info")).width, JSON.parse(tt("info")).height], [info.width, info.height]);
    assert.equal(ttStatus("font-size", "200").status, 1);
    assert.match(ttStatus("font-size").stderr, /needs a font size/);
    for (const bad of ["abc", "0x10", "1e1", "-9"]) assert.match(ttStatus("font-size", bad).stderr, new RegExp(`got "${bad}"`));
  } finally {
    tt("close", "--id", id);
  }
});

test("processes lists the program's tree and ls shows the engine and program pids", () => {
  const id = tt("new", "--name", "tree", "--", "node", path.join(import.meta.dirname, "fixtures", "tree.mjs")).split("\n")[0].trim();
  try {
    tt("wait", "--regex", "child \\d+");
    const child = Number(tt("screen").match(/child (\d+)/)[1]);
    const info = JSON.parse(tt("info"));
    assert.match(tt("ls"), new RegExp(`${id}\\s+tree\\s+${info.pid}\\s+${info.programPid}\\s`));
    const processes = JSON.parse(tt("processes", "--json"));
    assert.deepEqual(processes[0], { pid: info.programPid, ppid: info.pid, name: "node" });
    assert.deepEqual(processes.find((p) => p.pid === child), { pid: child, ppid: info.programPid, name: "node" });
    const rows = tt("processes").trim().split("\n").map((line) => line.split(/\s+/));
    assert.deepEqual(rows[0], ["pid", "ppid", "name"]);
    assert.ok(rows.some((row) => row.join(" ") === `${child} ${info.programPid} node`), JSON.stringify(rows));
    tt("press", "q");
    tt("wait", "--exit");
    assert.deepEqual(JSON.parse(tt("processes", "--json")), []);
    assert.equal(JSON.parse(tt("info")).programPid, null);
  } finally {
    tt("close", "--id", id);
  }
});

test("processes escapes control characters in names, and --json keeps them exact", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-names-"));
  const name = "zz\x1b[31m\tz";
  const program = path.join(dir, name);
  // A copy, not a symlink: a process is named after the file it runs. macOS kills a copied system binary until it is re-signed.
  fs.copyFileSync("/bin/sleep", program);
  fs.chmodSync(program, 0o755);
  if (process.platform === "darwin") execFileSync("codesign", ["--force", "--sign", "-", program], { stdio: "ignore" });
  // A lone argument with whitespace in it runs through sh -c; a second one makes new run the program directly.
  const id = tt("new", "--", program, "30").split("\n")[0].trim();
  try {
    let processes = [];
    for (const deadline = Date.now() + 10000; processes[0]?.name !== name && Date.now() < deadline; ) processes = JSON.parse(tt("processes", "--json"));
    assert.equal(processes[0]?.name, name, JSON.stringify(processes));
    const shown = tt("processes");
    assert.ok(!/[\x00-\x08\x0b-\x1f\x7f]/.test(shown), JSON.stringify(shown));
    assert.match(shown, /\d+\s+\d+\s+zz\\x1b\[31m\\x09z\n/);
  } finally {
    tt("close", "--id", id);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("dialog shows the file dialog the program opened, and choose and cancel answer it", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-cli-dialog-"));
  fs.writeFileSync(path.join(dir, "Zork.ttf"), "");
  const fixture = path.join(import.meta.dirname, "fixtures", "dialogs.mjs");
  const commands = [["zenity", "--file-selection", "--title=Add a font", "--file-filter=*.ttf"], ["kdialog", "--getexistingdirectory", dir], ["kdialog", "--getsavefilename", dir]];
  const id = tt("new", "--size", "250x10", "--cwd", dir, "--", "node", fixture, JSON.stringify(commands)).split("\n")[0].trim();
  try {
    assert.equal(tt("dialog"), `dialog 1: open a file (zenity)\nprompt  "Add a font"\ntypes   *.ttf\nfolder  ${os.homedir()}\n`);
    assert.match(ttStatus("dialog", "choose", "nope.ttf").stderr, /nope\.ttf: no such file or folder/);
    execFileSync(process.execPath, [cli, "dialog", "choose", "Zork.ttf"], { env, cwd: dir });
    tt("wait", "--text", `#0 rc=0 out="${path.join(fs.realpathSync(dir), "Zork.ttf")}\\n"`);
    assert.deepEqual(JSON.parse(tt("dialog", "--json")), { id: 2, kind: "folder", tool: "kdialog", types: [], multiple: false, prompt: null, folder: dir });
    tt("dialog", "cancel");
    tt("wait", "--text", "#1 rc=1");
    tt("wait", "--text", "#2 rc=1");
    const refused = ttStatus("dialog");
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /unsupported kdialog option: --getsavefilename/);
    assert.match(ttStatus("dialog", "--timeout", "100").stderr, /timed out after \d+ms waiting for a file dialog to open/);
    assert.match(ttStatus("dialog", "cancel").stderr, /no file dialog is open/);
  } finally {
    tt("close", "--id", id);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
