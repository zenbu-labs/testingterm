import { spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { connectSocket, engineFailure, readEngineLog, type Connection, type EngineConfig, type Reply } from "../engine.ts";
import { DESCRIBE_HEADER, connectInstance, describe, findInstance, listInstances, forgetInstance, logPath, newId, pruneLogs, removeInstance, socketPath, writeInstance, type InstanceRecord } from "../instances.ts";
import { LOGS_DIR, engineBinary } from "../paths.ts";
import { resolveCapabilities } from "../capabilities.ts";
import { boxes, findParams } from "../find.ts";
import { lastReport, waitForMatch } from "../observe.ts";
import { resumeTarget, type ResumeState } from "../resume.ts";
import { syncTheme } from "../sync.ts";
import type { Capabilities, FileDialog, ResumeRecord, ResumeReport, StatusRecord, StatusReport } from "../types.ts";
import type { Args } from "./args.ts";
import { UsageError } from "./args.ts";

type Handler = (args: Args) => Promise<number>;

function print(value: unknown) {
  process.stdout.write(typeof value === "string" ? (value.endsWith("\n") ? value : `${value}\n`) : `${JSON.stringify(value, null, 2)}\n`);
}

async function open(args: Args): Promise<{ record: InstanceRecord; connection: Connection }> {
  const record = findInstance(args.value("--id"));
  try {
    return { record, connection: await connectInstance(record) };
  } catch {
    forgetInstance(record);
    // fixme: placeholder copy
    throw new Error(`terminal ${record.id} is not responding; it was removed from the list`);
  }
}

async function call(args: Args, op: string, params: Record<string, unknown> = {}): Promise<Reply> {
  const { connection } = await open(args);
  try {
    return await connection.request(op, params);
  } finally {
    connection.close();
  }
}

function pattern(source: string): RegExp {
  try {
    const [prefix = "", flags] = /^\(\?([imsuv]+)\)/.exec(source) ?? [];
    return new RegExp(source.slice(prefix.length), flags);
  } catch (error) {
    throw new UsageError((error as Error).message);
  }
}

function artifactsDir(id: string): string {
  const dir = path.join(os.tmpdir(), "testingterm", id);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

function point(values: string[], cell: boolean): Record<string, unknown> {
  const [x, y] = values.map(Number);
  // fixme: placeholder copy
  if (!Number.isFinite(x) || !Number.isFinite(y)) throw new UsageError("needs <x> <y> as numbers");
  return cell ? { x, y, unit: "cell" } : { x, y };
}

function parseSize(size: string | undefined): { cols: number; rows: number } {
  if (!size) return { cols: 100, rows: 30 };
  const match = /^(\d+)x(\d+)$/.exec(size);
  // fixme: placeholder copy
  if (!match) throw new UsageError("--size must look like 100x30");
  return { cols: Number(match[1]), rows: Number(match[2]) };
}

const FEATURES: Record<string, keyof Capabilities> = {
  mouse: "mouse",
  "bracketed-paste": "bracketedPaste",
  "focus-events": "focusEvents",
  "synchronized-output": "synchronizedOutput",
  "alternate-screen": "alternateScreen",
  "kitty-keyboard": "kittyKeyboard",
  "kitty-graphics": "kittyGraphics",
  clipboard: "clipboard",
  "clipboard-read": "clipboardRead",
  "kitty-clipboard": "kittyClipboard",
  "program-resume": "programResume",
  "program-status": "programStatus",
  hyperlinks: "hyperlinks",
  title: "title",
  graphemes: "graphemes",
};

export function capabilitiesFrom(args: Args) {
  const preset = args.value("--capabilities") ?? process.env.TESTINGTERM_CAPABILITIES;
  const spec: Record<string, unknown> = { preset };
  for (const [flag, value] of [["--disable", false], ["--enable", true]] as const) {
    for (const list of args.values(flag)) {
      for (const name of list.split(",").map((n) => n.trim()).filter(Boolean)) {
        // fixme: placeholder copy
        if (!FEATURES[name]) throw new UsageError(`unknown feature "${name}" (${Object.keys(FEATURES).join(", ")})`);
        spec[FEATURES[name]] = value;
      }
    }
  }
  const colors = args.value("--colors");
  if (colors) spec.colors = /^\d+$/.test(colors) ? Number(colors) : colors;
  const term = args.value("--term");
  if (term) spec.term = term;
  const xtversion = args.value("--xtversion");
  if (xtversion !== undefined) spec.xtversion = xtversion;
  const writeSize = args.number("--write-size");
  if (writeSize !== undefined) spec.writeSize = writeSize;
  return resolveCapabilities(spec as Capabilities);
}

function commandOf(passthrough: string[]): string[] {
  if (passthrough.length === 1 && /\s/.test(passthrough[0])) return ["/bin/sh", "-c", passthrough[0]];
  return passthrough;
}

async function newCommand(args: Args): Promise<number> {
  const name = args.value("--name");
  const { cols, rows } = parseSize(args.value("--size"));
  const cwd = path.resolve(args.value("--cwd") ?? process.cwd());
  const env = Object.fromEntries(
    args.values("--env").map((pair) => {
      const at = pair.indexOf("=");
      // fixme: placeholder copy
      if (at < 1) throw new UsageError("--env must look like KEY=VALUE");
      return [pair.slice(0, at), pair.slice(at + 1)];
    }),
  );
  const requested = args.value("--theme") ?? process.env.TESTINGTERM_THEME ?? "dark";
  const synced = syncTheme(requested);
  const theme = synced?.theme ?? requested;
  const headed = args.flag("--headed");
  const titleBar = args.flag("--title-bar") || process.env.TESTINGTERM_TITLE_BAR === "1";
  const record = args.optional("--record");
  const profile = args.optional("--profile");
  const isolate = args.flag("--isolate");
  const hidden = args.flag("--hidden");
  const outputDelay = args.number("--output-delay");
  const capabilities = capabilitiesFrom(args);
  const json = args.flag("--json");
  args.positional();
  const command = commandOf(args.passthrough);
  const id = newId();
  const artifacts = artifactsDir(id);
  if (isolate) {
    const home = path.join(artifacts, "home");
    fs.mkdirSync(home, { recursive: true });
    Object.assign(env, { HOME: home, XDG_CONFIG_HOME: path.join(home, ".config"), XDG_DATA_HOME: path.join(home, ".local/share"), XDG_STATE_HOME: path.join(home, ".local/state"), XDG_CACHE_HOME: path.join(home, ".cache"), ZDOTDIR: home });
  }
  const config: EngineConfig = {
    command,
    cwd,
    env,
    cols,
    rows,
    fontSize: synced?.fontSize ?? 13,
    scale: 2,
    padding: 8,
    theme,
    headed,
    stdio: false,
    listen: socketPath(id),
    record: record === undefined ? undefined : record === true ? path.join(artifacts, `${id}.mp4`) : path.resolve(record),
    fps: 30,
    overlay: true,
    titleBar,
    profile: profile === undefined ? undefined : profile === true ? path.join(artifacts, `${id}.profile.json`) : path.resolve(profile),
    keepAlive: true,
    cursor: true,
    title: name ? `testingterm — ${name}` : undefined,
    visible: !hidden,
    outputDelay: outputDelay ?? 0,
    capabilities,
  };
  const label = command.length ? (command[0] === "/bin/sh" ? command[2].split(/\s+/)[0] : path.basename(command[0])) : "shell";
  return start(id, name ?? label, config, json);
}

const START_TIMEOUT_MS = 5000;

async function start(id: string, name: string, config: EngineConfig, json: boolean, extra: Record<string, unknown> = {}): Promise<number> {
  const socket = config.listen!;
  fs.mkdirSync(LOGS_DIR, { recursive: true });
  const logFile = logPath(id);
  const log = fs.openSync(logFile, "w");
  const child = spawn(engineBinary(config.headed), ["--config", JSON.stringify(config)], { detached: true, stdio: ["ignore", "pipe", log] });
  child.unref();
  fs.closeSync(log);
  // Pruning overlaps the engine's startup; the start timeout counts from after it.
  pruneLogs();
  const deadline = Date.now() + START_TIMEOUT_MS;
  // The engine runs detached, so one that never came up would outlive this command; stop it before saying why.
  const notStarted = async (timedOut: boolean) => {
    await stopEngine(child);
    removeInstance(id);
    const detail = engineFailure(readEngineLog(logFile), true);
    // fixme: placeholder copy
    return new Error(`the terminal did not start${timedOut ? ` within ${START_TIMEOUT_MS / 1000} seconds` : ""}${detail ? `: ${detail}` : ""}`);
  };
  // The engine writes one line to stdout once its socket is listening, and closes stdout without one if it fails.
  const stdout = child.stdout!;
  const started = await Promise.race([
    new Promise<"listening" | "closed">((resolve) => {
      stdout.once("data", () => resolve("listening"));
      stdout.once("end", () => resolve("closed"));
    }),
    sleep(START_TIMEOUT_MS, "timeout" as const, { ref: false }),
  ]);
  stdout.destroy();
  if (started !== "listening") throw await notStarted(started === "timeout");
  let programPid: number | null = null;
  let connection: Connection;
  try {
    connection = await connectSocket(socket, logFile);
  } catch {
    throw await notStarted(false);
  }
  try {
    // A slow answer only costs the program pid in the instance record, never the start.
    const info = connection.request("info").then((reply) => (reply.programPid as number | null) ?? null);
    programPid = await Promise.race([info, sleep(Math.max(0, deadline - Date.now()), null, { ref: false })]);
  } catch {
    // The engine listens before it starts the program, so it can still fail after this command connected.
    throw await notStarted(false);
  } finally {
    connection.close();
  }
  const instance: InstanceRecord = {
    id,
    name,
    pid: child.pid ?? 0,
    programPid,
    socket,
    command: config.command,
    cwd: config.cwd!,
    cols: config.cols,
    rows: config.rows,
    createdAt: Date.now(),
    owner: "cli",
    ownerPid: process.pid,
    artifacts: artifactsDir(id),
    headed: config.headed,
    config,
  };
  writeInstance(instance);
  const { config: _, ...shown } = instance;
  if (json) print({ ...shown, ...extra });
  // fixme: placeholder copy
  else print(`${id}\n(testingterm screen --id ${id} to read it, testingterm close --id ${id} when done)`);
  return 0;
}

async function lsCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  args.positional();
  const all = listInstances();
  if (json) print(all.map(({ config: _, ...record }) => record));
  // fixme: placeholder copy
  else print(all.length ? `${DESCRIBE_HEADER}\n${all.map(describe).join("\n")}` : "no terminals running");
  return 0;
}

function header(screen: Reply): string {
  const parts: string[] = [];
  const cursor = screen.cursor as { col: number; row: number; visible: boolean } | null;
  parts.push(cursor ? `cursor ${cursor.col},${cursor.row}${cursor.visible ? "" : " (hidden)"}` : "cursor off screen");
  const composition = screen.composition as { text: string; col: number; row: number } | null;
  // fixme: placeholder copy
  if (composition) parts.push(`composing ${JSON.stringify(composition.text)} at ${composition.col},${composition.row}`);
  parts.push(`${screen.cols}x${screen.rows}`);
  if (screen.title) parts.push(`title ${JSON.stringify(screen.title)}`);
  if (screen.altScreen) parts.push("alt screen");
  if (screen.mouseTracking) parts.push("mouse on");
  if (screen.kittyKeyboard) parts.push(`kitty keys ${screen.kittyKeyboard}`);
  // fixme: placeholder copy
  if (screen.pasteEvents) parts.push("paste events");
  if (screen.exited) parts.push(`exited ${screen.exitCode ?? screen.signal ?? ""}`.trim());
  return `[${parts.join(" · ")}]`;
}

async function screenCommand(args: Args): Promise<number> {
  const styles = args.flag("--styles");
  const json = args.flag("--json");
  args.positional();
  const screen = await call(args, "screen", { styles });
  const { id: _, ok: __, version: _version, ...rest } = screen;
  if (json) {
    print(rest);
    return 0;
  }
  if (styles) {
    const rows = screen.styles as Array<Array<Record<string, unknown>>>;
    print(header(screen));
    rows.forEach((spans, row) => {
      const meaningful = spans.filter((s) => Object.keys(s).length > 2 || String(s.text).trim());
      if (!meaningful.length) return;
      print(`${String(row).padStart(3)}: ${meaningful.map((s) => {
        const { text, col: ___, ...style } = s;
        const tags = Object.entries(style).map(([k, v]) => (v === true ? k : `${k}=${v}`)).join(" ");
        const shown = JSON.stringify(String(text).trimEnd() || " ");
        return tags ? `[${tags}]${shown}` : shown;
      }).join(" ")}`);
    });
    return 0;
  }
  print(`${header(screen)}\n${screen.text}`);
  return 0;
}

async function clipboardCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const list = args.flag("--list");
  const mimes = args.values("--mime");
  const files = args.values("--file");
  const out = args.value("--out");
  const values = args.positional();
  // fixme: placeholder copy
  if (list && (values.length || mimes.length || files.length || out !== undefined)) throw new UsageError("--list takes no text, --mime, --file or --out");
  if (files.length || out !== undefined) {
    // fixme: placeholder copy
    if (values.length) throw new UsageError("give either text or --mime with --file/--out, not both");
    // fixme: placeholder copy
    if (out !== undefined && (files.length || mimes.length !== 1)) throw new UsageError("--out needs exactly one --mime and no --file");
    // fixme: placeholder copy
    if (files.length && files.length !== mimes.length) throw new UsageError("give one --mime for each --file");
  // fixme: placeholder copy
  } else if (mimes.length) throw new UsageError("--mime needs --file (to set) or --out (to save)");
  if (files.length) {
    const data = mimes.map((mime, i) => ({ mime, data: fs.readFileSync(files[i]).toString("base64") }));
    await call(args, "clipboard", { data });
    return 0;
  }
  if (out !== undefined || list) {
    const reply = await call(args, "clipboard", { data: true });
    const data = reply.data as { mime: string; data: string }[];
    if (list) {
      const sizes = data.map(({ mime, data }) => ({ mime, bytes: Buffer.from(data, "base64").length }));
      if (json) print(JSON.stringify(sizes));
      else sizes.forEach(({ mime, bytes }) => print(`${escapeControls(mime)} ${bytes}`));
      return reply.text === null ? 1 : 0;
    }
    const found = data.find((entry) => entry.mime === mimes[0]);
    // fixme: placeholder copy
    if (!found) throw new Error(`the clipboard has no ${escapeControls(mimes[0])}${data.length ? ` (it has ${data.map((d) => escapeControls(d.mime)).join(", ")})` : ""}`);
    fs.writeFileSync(out!, Buffer.from(found.data, "base64"));
    return 0;
  }
  const set = values.length > 0;
  const reply = await call(args, "clipboard", set ? { text: unescape(values.join(" ")) } : {});
  const text = reply.text as string | null;
  if (json) print(JSON.stringify(text));
  else if (!set && text !== null) print(escapeControls(text));
  return text === null ? 1 : 0;
}

// The program chose these bytes; escape control characters so they can't drive the terminal printing them.
function escapeControls(text: string): string {
  return text.replace(/[\x00-\x08\x0b-\x1f\x7f-\x9f]/g, (c) => `\\x${c.charCodeAt(0).toString(16).padStart(2, "0")}`);
}

function shellWord(word: string): string {
  return /^[\w@%+=:,./-]+$/.test(word) ? escapeControls(word) : escapeControls(JSON.stringify(word));
}

function describeReport(report: ResumeReport): string {
  const parts: string[] = [report.verdict.padEnd(9)];
  if (report.pid !== undefined) parts.push(`pid ${report.pid}`);
  if (report.argv) parts.push(report.argv.map(shellWord).join(" "));
  if (report.cwd !== undefined) parts.push(`(in ${shellWord(report.cwd)})`);
  if (report.reason) parts.push(`· ${escapeControls(report.reason)}`);
  return parts.join("  ");
}

async function resumeRecordCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const all = args.flag("--reports");
  args.positional();
  const reply = await call(args, "resume");
  const record = reply.record as ResumeRecord | null;
  const reports = reply.reports as ResumeReport[];
  if (all) {
    if (json) print(reports);
    // fixme: placeholder copy
    else print(reports.length ? reports.map(describeReport).join("\n") : "no reports");
    return 0;
  }
  if (json) print(record);
  // fixme: placeholder copy
  else if (!record) print(`no resume record (${escapeControls(lastReport(reports.at(-1)))})`);
  // fixme: placeholder copy
  else print(`argv  ${record.argv.map(shellWord).join(" ")}\ncwd   ${record.cwd === null ? "unknown" : shellWord(record.cwd)}\npid   ${record.pid}\ntime  ${record.time}`);
  return record ? 0 : 1;
}

// fixme: placeholder copy
const statusId = (id: string | null) => id ?? "(root)";

// fixme: placeholder copy
function describeStatus(record: NonNullable<StatusReport["record"]>, idWidth = 0): string {
  const parts = [statusId(record.id).padEnd(idWidth), record.state.padEnd(7)];
  if (record.kind !== null) parts.push(record.kind);
  if (record.progress !== null) parts.push(`${record.progress}%`);
  if (record.app !== null) parts.push(`app ${record.app}`);
  if (record.title !== null) parts.push(`title ${escapeControls(JSON.stringify(record.title))}`);
  if (record.msg !== null) parts.push(`msg ${escapeControls(JSON.stringify(record.msg))}`);
  return parts.join("  ").trimEnd();
}

// fixme: placeholder copy
function describeStatusReport(report: StatusReport): string {
  const time = new Date(report.at).toISOString().slice(11, 23);
  const what = report.record ? describeStatus(report.record) : escapeControls(JSON.stringify(report.body));
  return [time, report.verdict.padEnd(8), what, ...(report.reason ? [`· ${escapeControls(report.reason)}`] : [])].join("  ");
}

async function statusCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const all = args.flag("--reports");
  args.positional();
  const reply = await call(args, "status", all ? { reports: true } : {});
  if (all) {
    const reports = reply.reports as StatusReport[];
    if (json) print(reports);
    // fixme: placeholder copy
    else print(reports.length ? reports.map(describeStatusReport).join("\n") : "no reports");
    return 0;
  }
  const records = reply.records as StatusRecord[];
  const width = Math.max(0, ...records.map((record) => statusId(record.id).length));
  if (json) print(records);
  // fixme: placeholder copy
  else if (!records.length) print(`no status records (${escapeControls(lastReport(reply.last as StatusReport | null))})`);
  else print(records.map((record) => describeStatus(record, width)).join("\n"));
  return records.length ? 0 : 1;
}

async function dialogCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const timeout = args.number("--timeout") ?? 5000;
  const [action, ...paths] = args.positional();
  if (action === "choose" || action === "cancel") {
    // fixme: placeholder copy
    if (action === "choose" && !paths.length) throw new UsageError("choose needs at least one path");
    // fixme: placeholder copy
    if (action === "cancel" && paths.length) throw new UsageError("cancel takes no paths");
    await call(args, "dialog", { action, paths: paths.map((p) => path.resolve(p)) });
    return 0;
  }
  // fixme: placeholder copy
  if (action !== undefined) throw new UsageError(`unknown dialog action ${action}; use choose or cancel`);
  const dialog = (await call(args, "dialog", { action: "wait", timeout })).dialog as FileDialog;
  if (json) print(dialog);
  else {
    // fixme: placeholder copy
    const lines = [
      `dialog ${dialog.id}: ${dialog.kind === "folder" ? "choose a folder" : "open a file"} (${dialog.tool})${dialog.multiple ? ", several allowed" : ""}`,
      ...(dialog.prompt === null ? [] : [`prompt  ${escapeControls(JSON.stringify(dialog.prompt))}`]),
      ...(dialog.types.length ? [`types   ${dialog.types.map(escapeControls).join(" ")}`] : []),
      `folder  ${escapeControls(dialog.folder)}`,
    ];
    print(lines.join("\n"));
  }
  return 0;
}

async function resumeCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  args.positional();
  const instance = findInstance(args.value("--id"));
  // fixme: placeholder copy
  if (!instance.config) throw new Error(`terminal ${instance.id} was started by a script, not testingterm new; resume it there with term.resume()`);
  // fixme: placeholder copy
  if (!(instance.config.capabilities as Capabilities | undefined)?.programResume) throw new Error(`program resume is off for terminal ${instance.id}; start it with testingterm new --enable program-resume`);
  const launchCwd = instance.config.cwd!;
  resumeTarget((await call(args, "resume")) as unknown as ResumeState, launchCwd);
  const reply = await closeEngine(instance);
  const files = closedFiles(reply);
  // fixme: placeholder copy
  if (!reply) throw new Error(`terminal ${instance.id} did not answer the close request, so its resume record is unknown`);
  const target = resumeTarget((reply.resume as ResumeState | undefined) ?? { record: null, reports: [] }, launchCwd);
  const id = newId();
  const artifacts = artifactsDir(id);
  const config: EngineConfig = {
    ...instance.config,
    command: target.argv,
    cwd: target.cwd,
    listen: socketPath(id),
    record: instance.config.record && path.join(artifacts, `${id}.mp4`),
    profile: instance.config.profile && path.join(artifacts, `${id}.profile.json`),
  };
  const code = await start(id, instance.name, config, json, { closed: { id: instance.id, files } });
  // fixme: placeholder copy
  if (!json) print(`closed ${instance.id}${files.length ? `\n${files.join("\n")}` : ""}`);
  return code;
}

async function scrollbackCommand(args: Args): Promise<number> {
  args.positional();
  print(String((await call(args, "scrollback")).text ?? ""));
  return 0;
}

async function findCommand(args: Args): Promise<number> {
  const regex = args.flag("--regex");
  const json = args.flag("--json");
  const [text] = args.positional();
  // fixme: placeholder copy
  if (!text) throw new UsageError("needs the text to find");
  const query = regex ? pattern(text) : text;
  const matches = boxes(await call(args, "find", findParams(query)), query);
  if (json) print(matches);
  // fixme: placeholder copy
  else print(matches.length ? matches.map((m) => `row ${m.row} col ${m.col} (${m.width} cells)  center ${Math.round(m.center.x)},${Math.round(m.center.y)}  ${JSON.stringify(m.text)}`).join("\n") : "not on screen");
  return matches.length ? 0 : 1;
}

function unescape(text: string): string {
  return text.replace(/\\(n|r|t|e|\\)/g, (_, c: string) => ({ n: "\n", r: "\r", t: "\t", e: "\x1b", "\\": "\\" })[c]!);
}

async function typeCommand(args: Args): Promise<number> {
  const delay = args.number("--delay");
  const text = args.positional().join(" ");
  // fixme: placeholder copy
  if (!text) throw new UsageError("needs the text to type");
  await call(args, "type", { text: unescape(text), delay });
  return 0;
}

async function pressCommand(args: Args): Promise<number> {
  const count = args.number("--count");
  const down = args.flag("--down");
  const up = args.flag("--up");
  const keys = args.positional();
  // fixme: placeholder copy
  if (!keys.length) throw new UsageError("needs at least one key, like Enter or ctrl+c");
  if (down || up) {
    // fixme: placeholder copy
    if (down === up || keys.length > 1 || count !== undefined) throw new UsageError("--down and --up take one key, without --count or each other");
    await call(args, down ? "keyDown" : "keyUp", { key: keys[0] });
    return 0;
  }
  await call(args, "press", { keys, count });
  return 0;
}

async function pasteCommand(args: Args): Promise<number> {
  const values = args.positional();
  await call(args, "paste", values.length ? { text: unescape(values.join(" ")) } : {});
  return 0;
}

async function composeCommand(args: Args): Promise<number> {
  const end = args.flag("--end");
  const text = args.positional().join(" ");
  // fixme: placeholder copy
  if (end === Boolean(text)) throw new UsageError("needs the text to compose, or --end to end the composition");
  await call(args, "compose", { text: end ? "" : unescape(text) });
  return 0;
}

async function clickCommand(args: Args): Promise<number> {
  const cell = args.flag("--cell");
  const text = args.value("--text");
  const nth = args.number("--nth");
  const button = args.flag("--right") ? "right" : args.flag("--middle") ? "middle" : "left";
  const double = args.flag("--double");
  const timeout = args.number("--timeout") ?? 5000;
  const values = args.positional();
  const { connection } = await open(args);
  try {
    let target: Record<string, unknown>;
    let label: string;
    if (text !== undefined) {
      await connection.request("wait", { text, timeout });
      const matches = (await connection.request("find", { text })).matches as Array<{ row: number; col: number; width: number; center: { x: number; y: number } }>;
      if (matches.length > 1 && nth === undefined) {
        // fixme: placeholder copy
        throw new Error(`"${text}" is on screen ${matches.length} times; pass --nth <n>:\n${matches.map((m, i) => `  ${i}: row ${m.row} col ${m.col}`).join("\n")}`);
      }
      const match = matches[nth ?? 0];
      // fixme: placeholder copy
      if (!match) throw new Error(`no match ${nth} for "${text}"`);
      target = match.center;
      label = `"${text}" at row ${match.row} col ${match.col + Math.floor(match.width / 2)}`;
    } else {
      target = point(values, cell);
      label = cell ? `cell ${values[0]},${values[1]}` : `${values[0]},${values[1]}`;
    }
    const reply = await connection.request("mouse", { action: double ? "dblclick" : "click", ...target, button });
    // fixme: placeholder copy
    print(reply.sent ? `clicked ${label}` : `clicked ${label}, but the program has mouse reporting off, so it got nothing`);
  } finally {
    connection.close();
  }
  return 0;
}

async function moveCommand(args: Args): Promise<number> {
  const cell = args.flag("--cell");
  await call(args, "mouse", { action: "move", ...point(args.positional(), cell) });
  return 0;
}

async function dragCommand(args: Args): Promise<number> {
  const cell = args.flag("--cell");
  const steps = args.number("--steps");
  const duration = args.number("--duration");
  const [x1, y1, x2, y2] = args.positional();
  await call(args, "drag", { from: point([x1, y1], cell), to: point([x2, y2], cell), steps, duration });
  return 0;
}

async function wheelCommand(args: Args): Promise<number> {
  const [lines, x, y] = args.positional();
  const info = await call(args, "info");
  await call(args, "mouse", { action: "wheel", deltaY: Number(lines), x: x ? Number(x) : Number(info.width) / 2, y: y ? Number(y) : (Number(info.titleBarHeight) + Number(info.height)) / 2 });
  return 0;
}

async function waitForRegex(args: Args, regex: RegExp, options: { timeout: number; scrollback: boolean }): Promise<number> {
  const { connection } = await open(args);
  try {
    const { match, elapsedMs } = await waitForMatch(connection, regex, options);
    // fixme: placeholder copy
    print(`ok after ${elapsedMs}ms${match ? `: ${JSON.stringify(match)}` : ""}`);
    return 0;
  } finally {
    connection.close();
  }
}

async function waitCommand(args: Args): Promise<number> {
  const timeout = args.number("--timeout") ?? 5000;
  const scrollback = args.flag("--scrollback");
  const params: Record<string, unknown> = { timeout, scrollback };
  const text = args.value("--text");
  const regex = args.value("--regex");
  const gone = args.value("--gone");
  const idle = args.number("--idle");
  const stable = args.number("--stable");
  const title = args.value("--title");
  const exit = args.flag("--exit");
  const positional = args.positional();
  if (text !== undefined) params.text = text;
  else if (regex !== undefined) return waitForRegex(args, pattern(regex), { timeout, scrollback });
  else if (gone !== undefined) params.gone = gone;
  else if (idle !== undefined) params.idle = idle;
  else if (stable !== undefined) params.stable = stable;
  else if (title !== undefined) params.title = title;
  else if (exit) params.exit = true;
  else if (positional.length) params.text = positional.join(" ");
  // fixme: placeholder copy
  else throw new UsageError("needs a condition: --text, --regex, --gone, --idle, --stable, --title or --exit");
  const reply = await call(args, "wait", params);
  // fixme: placeholder copy
  if (exit) print(`exited with code ${reply.exitCode ?? "?"}${reply.signal ? ` (${reply.signal})` : ""} after ${reply.elapsedMs}ms`);
  else print(`ok after ${reply.elapsedMs}ms`);
  return 0;
}

async function screenshotCommand(args: Args): Promise<number> {
  const cursor = !args.flag("--no-cursor");
  const [file] = args.positional();
  const { record, connection } = await open(args);
  try {
    const target = file ? path.resolve(file) : path.join(record.artifacts, `${record.id}-${Date.now()}.png`);
    const reply = await connection.request("screenshot", { path: target, cursor });
    print(`${reply.path}  (${reply.width}x${reply.height})`);
  } finally {
    connection.close();
  }
  return 0;
}

async function recordCommand(args: Args): Promise<number> {
  const fps = args.number("--fps");
  const [action, file] = args.positional();
  const { record, connection } = await open(args);
  try {
    if (action === "start") {
      const target = file ? path.resolve(file) : path.join(record.artifacts, `${record.id}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}.mp4`);
      await connection.request("record", { action: "start", path: target, fps });
      // fixme: placeholder copy
      print(`recording to ${target} (testingterm record stop to finish)`);
    } else if (action === "stop") {
      const reply = await connection.request("record", { action: "stop", path: file === undefined ? undefined : path.resolve(file) });
      const dropped = reply.droppedFrames as number;
      // fixme: placeholder copy
      print(`${reply.path}  (${((reply.durationMs as number) / 1000).toFixed(1)}s${dropped ? `, ${dropped} frames dropped` : ""})`);
    } else {
      // fixme: placeholder copy
      throw new UsageError("needs start or stop");
    }
  } finally {
    connection.close();
  }
  return 0;
}

async function framesCommand(args: Args): Promise<number> {
  const max = args.number("--max");
  const json = args.flag("--json");
  const [action] = args.positional();
  if (action === "start") {
    await call(args, "frames", { action: "start", maxFrames: max });
    // fixme: placeholder copy
    print("capturing frames (testingterm frames stop to print them)");
  } else if (action === "stop") {
    const reply = await call(args, "frames", { action: "stop" });
    const frames = (reply.frames as { at: number; screen: { text: string } }[]).map(({ at, screen }) => ({ at, text: screen.text, screen }));
    if (json) print(frames);
    // fixme: placeholder copy
    else if (frames.length === 0) print("no frames: the screen did not change");
    else print(frames.map((frame, index) => `--- frame ${index + 1} +${Math.round(frame.at)}ms\n${frame.text}`).join("\n"));
  } else {
    // fixme: placeholder copy
    throw new UsageError("needs start or stop");
  }
  return 0;
}

async function profileCommand(args: Args): Promise<number> {
  const [action, file] = args.positional();
  const { record, connection } = await open(args);
  try {
    if (action === "start") {
      const target = file ? path.resolve(file) : path.join(record.artifacts, `${record.id}-${Date.now()}.profile.json`);
      await connection.request("profile", { action: "start", path: target });
      // fixme: placeholder copy
      print(`profiling to ${target} (testingterm profile stop to finish)`);
    } else if (action === "stop") {
      const reply = await connection.request<{ path: string; summary?: { program?: Record<string, number>; terminal?: Record<string, number> } }>("profile", { action: "stop" });
      // fixme: placeholder copy
      print(`${reply.path}\nopen it at https://ui.perfetto.dev`);
      const { program, terminal } = reply.summary ?? {};
      // fixme: placeholder copy
      if (program) print(`program and its child processes, on average: ${describeUsage(program)}`);
      // fixme: placeholder copy
      if (terminal) print(`terminal, on average: ${describeUsage(terminal)}; ${terminal.output_ms} ms taking in ${terminal.output_batches} output ${terminal.output_batches === 1 ? "batch" : "batches"}, ${terminal.parse_ms} ms of it parsing`);
    } else {
      // fixme: placeholder copy
      throw new UsageError("needs start or stop");
    }
  } finally {
    connection.close();
  }
  return 0;
}

function describeUsage(usage: Record<string, number>): string {
  // fixme: placeholder copy
  const parts = [
    usage.cpu_percent !== undefined && `${usage.cpu_percent}% cpu`,
    `${usage.rss_mb} MB rss (max ${usage.max_rss_mb} MB)`,
    usage.interrupt_wakeups_per_s !== undefined && `${usage.interrupt_wakeups_per_s} interrupt wakeups/s`,
    usage.pkg_idle_wakeups_per_s !== undefined && `${usage.pkg_idle_wakeups_per_s} package idle wakeups/s`,
    usage.energy_mw !== undefined && `${usage.energy_mw} mW`,
  ];
  return parts.filter(Boolean).join(", ");
}

async function resizeCommand(args: Args): Promise<number> {
  const [cols, rows] = args.positional().map(Number);
  // fixme: placeholder copy
  if (!cols || !rows) throw new UsageError("needs <cols> <rows>");
  await call(args, "resize", { cols, rows });
  return 0;
}

async function fontSizeCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const [points] = args.positional();
  // fixme: placeholder copy
  if (points === undefined) throw new UsageError("needs a font size in points, like 9");
  // fixme: placeholder copy
  if (!/^(\d+(\.\d*)?|\.\d+)$/.test(points)) throw new UsageError(`font size must be a number of points like 9 or 12.5, got "${points}"`);
  const { cols, rows, cellWidth, cellHeight } = await call(args, "fontSize", { points: Number(points) });
  if (json) print({ cols, rows, cellWidth, cellHeight });
  // fixme: placeholder copy
  else print(`font size ${points}: ${cols}x${rows} grid, ${cellWidth}x${cellHeight}px cells`);
  return 0;
}

async function visibilityCommand(args: Args): Promise<number> {
  const [state, extra] = args.positional();
  // fixme: placeholder copy
  if ((state !== "visible" && state !== "hidden") || extra !== undefined) throw new UsageError("needs visible or hidden");
  await call(args, "visibility", { visible: state === "visible" });
  return 0;
}

async function outputDelayCommand(args: Args): Promise<number> {
  const [ms, extra] = args.positional();
  // fixme: placeholder copy
  if (!/^\d+(\.\d*)?$/.test(ms ?? "") || extra !== undefined) throw new UsageError("needs a delay in milliseconds, like 200, or 0 for none");
  await call(args, "outputDelay", { ms: Number(ms) });
  return 0;
}

async function signalCommand(args: Args): Promise<number> {
  const [signal] = args.positional();
  // fixme: placeholder copy
  if (!signal) throw new UsageError("needs a signal, like SIGINT or TERM");
  await call(args, "signal", { signal });
  return 0;
}

async function scrollCommand(args: Args): Promise<number> {
  const [lines] = args.positional();
  await call(args, "scroll", { lines: Number(lines) });
  return 0;
}

// The engine leads its own process group (it is spawned detached), so the group signal also reaches helpers it started;
// the program runs in its own session and gets SIGHUP when the engine's pty closes, as on close.
async function stopEngine(child: ChildProcess) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  child.ref();
  const exited = once(child, "exit").then(() => true, () => false);
  const signal = (name: NodeJS.Signals) => {
    try {
      process.kill(-child.pid!, name);
    } catch {
      child.kill(name);
    }
  };
  const within = async (ms: number) => {
    const timer = new AbortController();
    const done = await Promise.race([exited, sleep(ms, false, { signal: timer.signal })]);
    timer.abort();
    return done;
  };
  signal("SIGTERM");
  if (await within(1000)) return;
  signal("SIGKILL");
  await within(1000);
  child.unref();
}

async function closeEngine(record: InstanceRecord): Promise<Reply | null> {
  let connection: Connection;
  try {
    connection = await connectInstance(record);
  } catch {
    try {
      process.kill(record.pid, "SIGTERM");
    } catch {}
    forgetInstance(record);
    return null;
  }
  // A failed close usually means the engine already exited, and its pid may belong to another process by now.
  let reply: Reply | null = null;
  try {
    reply = await connection.request("close").catch(() => null);
    return reply;
  } finally {
    connection.close();
    // A terminal that didn't answer may have crashed, so its log is kept to say why.
    if (reply) {
      removeInstance(record.id);
      fs.rmSync(logPath(record.id), { force: true });
    } else {
      forgetInstance(record);
    }
  }
}

function closedFiles(reply: Reply | null): string[] {
  return [reply?.video, ...((reply?.recordings as string[] | undefined) ?? []), reply?.profile].filter((v): v is string => typeof v === "string");
}

async function closeOne(record: InstanceRecord): Promise<string[]> {
  return closedFiles(await closeEngine(record));
}

async function closeCommand(args: Args): Promise<number> {
  const all = args.flag("--all");
  const id = args.value("--id");
  args.positional();
  const targets = all ? listInstances() : [findInstance(id)];
  for (const record of targets) {
    const files = await closeOne(record);
    // fixme: placeholder copy
    print(`closed ${record.id}${files.length ? `\n${files.join("\n")}` : ""}`);
  }
  return 0;
}

async function reportCommand(args: Args): Promise<number> {
  const pass = args.value("--pass");
  const failed = args.value("--fail");
  args.positional();
  // fixme: placeholder copy
  if (pass === undefined && failed === undefined) throw new UsageError("needs --pass <reason> or --fail <reason>");
  await call(args, "report", { result: { pass: pass !== undefined, reason: pass ?? failed } });
  // fixme: placeholder copy
  print("reported");
  return 0;
}

async function themeCommand(args: Args): Promise<number> {
  const base = args.value("--base");
  const custom = Object.fromEntries(
    [
      ["background", args.value("--background")],
      ["foreground", args.value("--foreground")],
      ["cursor", args.value("--cursor")],
      ["cursorText", args.value("--cursor-text")],
    ].filter(([, v]) => v !== undefined),
  );
  const [name] = args.positional();
  const theme = Object.keys(custom).length || base ? { base: base ?? name, ...custom } : name;
  // fixme: placeholder copy
  if (!theme) throw new UsageError("needs a theme name (testingterm themes lists them) or colors like --background #000000");
  const reply = await call(args, "theme", { theme: syncTheme(theme)?.theme ?? theme });
  // fixme: placeholder copy
  print(`theme set (background ${reply.background}, foreground ${reply.foreground})`);
  return 0;
}

async function themesCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  const filter = args.positional().join(" ").toLowerCase();
  const { GHOSTTY_THEMES, REX_THEMES } = await import("../themes.gen.ts");
  const names = ["dark", "light", "ghostty", "rex", ...GHOSTTY_THEMES, ...REX_THEMES].filter((name) => name.toLowerCase().includes(filter));
  if (json) print(names);
  // fixme: placeholder copy
  else print(names.length ? names.join("\n") : `no theme matches "${filter}"`);
  return names.length ? 0 : 1;
}

async function processesCommand(args: Args): Promise<number> {
  const json = args.flag("--json");
  args.positional();
  const { processes } = (await call(args, "processes")) as Reply & { processes: { pid: number; ppid: number; name: string }[] };
  // Tabs and newlines too, so a name can't break the columns.
  const shown = (text: string) => escapeControls(text).replace(/[\t\n]/g, (c) => `\\x0${c.charCodeAt(0).toString(16)}`);
  const rows = [["pid", "ppid", "name"], ...processes.map((p) => [String(p.pid), String(p.ppid), shown(p.name)])];
  if (json) print(processes);
  // fixme: placeholder copy
  else if (processes.length === 0) print("the program has exited");
  else print(rows.map(([pid, ppid, name]) => `${pid.padEnd(8)}${ppid.padEnd(8)}${name}`).join("\n"));
  return 0;
}

async function infoCommand(args: Args): Promise<number> {
  args.positional();
  const { id: _, ok: __, ...info } = await call(args, "info");
  print(info);
  return 0;
}

export const COMMANDS: Record<string, Handler> = {
  new: newCommand,
  ls: lsCommand,
  screen: screenCommand,
  scrollback: scrollbackCommand,
  clipboard: clipboardCommand,
  "resume-record": resumeRecordCommand,
  resume: resumeCommand,
  status: statusCommand,
  dialog: dialogCommand,
  find: findCommand,
  type: typeCommand,
  press: pressCommand,
  paste: pasteCommand,
  compose: composeCommand,
  click: clickCommand,
  move: moveCommand,
  drag: dragCommand,
  wheel: wheelCommand,
  wait: waitCommand,
  screenshot: screenshotCommand,
  record: recordCommand,
  frames: framesCommand,
  profile: profileCommand,
  resize: resizeCommand,
  "font-size": fontSizeCommand,
  visibility: visibilityCommand,
  "output-delay": outputDelayCommand,
  signal: signalCommand,
  scroll: scrollCommand,
  close: closeCommand,
  report: reportCommand,
  info: infoCommand,
  processes: processesCommand,
  theme: themeCommand,
  themes: themesCommand,
};
