import fs from "node:fs";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { callSite, currentScope, safeName, settings, shareInstanceof, type Scope } from "./context.ts";
import { EngineError, startEngine, type Connection, type Engine, type EngineConfig, type Reply } from "./engine.ts";
import { newId, removeInstance, socketPath, writeInstance, type InstanceRecord } from "./instances.ts";
import { resolveCapabilities } from "./capabilities.ts";
import { resumeTarget, type ResumeState } from "./resume.ts";
import { syncTheme } from "./sync.ts";
import { Locator, type TextQuery } from "./locator.ts";
import { boxes, findParams } from "./find.ts";
import { internals, waitForMatch, type Read } from "./observe.ts";
import type {
  Box,
  CapabilitiesOption,
  ClickOptions,
  ExitStatus,
  FileDialog,
  ProcessInfo,
  Frame,
  FramesOptions,
  FramesResult,
  LaunchOptions,
  Pixels,
  PixelsOptions,
  Point,
  ResumeRecord,
  ResumeReport,
  Screen,
  Shot,
  StatusRecord,
  StatusReport,
  StyledSpan,
  Theme,
  VerifyOptions,
  VerifyResult,
  WaitOptions,
} from "./types.ts";

interface Geometry {
  cellWidth: number;
  cellHeight: number;
  padding: number;
  titleBarHeight: number;
  width: number;
  height: number;
}

const SHELL_BUILTINS = new Set(["exit", "cd", "export", "source", ".", "set", "unset", "alias", "eval", "exec", "read", "trap", "wait", "ulimit", "umask", "shift", "return", "break", "continue", "readonly", "local", "type", "hash", "jobs", "fg", "bg"]);

function argv(command: LaunchOptions["command"]): string[] {
  if (command === undefined) return [];
  if (Array.isArray(command)) return command;
  const simple = /^[\w@%+=:,./-]+(\s+[\w@%+=:,./-]+)*$/.test(command.trim()) && !SHELL_BUILTINS.has(command.trim().split(/\s+/)[0]);
  return ["/bin/sh", "-c", simple ? `exec ${command.trim()}` : command];
}

function label(command: string[]): string {
  if (command.length === 0) return "shell";
  if (command[0] === "/bin/sh" && command[1] === "-c") return command[2].replace(/^exec\s+/, "").split(/\s+/)[0];
  return path.basename(command[0]);
}

type PixelsReply = { x: number; y: number; width: number; height: number; rgba: string } & Reply;

function regionParam(region: PixelsOptions["region"]) {
  return region && { x: region.x, y: region.y, w: region.w, h: region.h };
}

function toPixels(reply: PixelsReply): Pixels {
  const bytes = Buffer.from(reply.rgba, "base64");
  const rgba = new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const { x, y, width, height } = reply;
  return {
    x,
    y,
    width,
    height,
    rgba,
    at(px: number, py: number) {
      const col = Math.floor(px) - x;
      const row = Math.floor(py) - y;
      if (col < 0 || row < 0 || col >= width || row >= height) {
        // fixme: placeholder copy
        throw new RangeError(`pixel ${px},${py} is outside these pixels (${x},${y} ${width}x${height})`);
      }
      const i = (row * width + col) * 4;
      return [rgba[i]!, rgba[i + 1]!, rgba[i + 2]!, rgba[i + 3]!];
    },
  };
}

const keptHomes = new Set<string>();
let cleanupHooked = false;

// A closed terminal's isolated HOME stays while it has a resume record, so resume() can reuse it; it goes when its scope ends, or at the latest when the process exits.
function keepHome(home: string, scope: Scope) {
  if (!cleanupHooked) process.once("exit", () => keptHomes.forEach((dir) => fs.rmSync(dir, { recursive: true, force: true })));
  cleanupHooked = true;
  keptHomes.add(home);
  scope.homes.add(home);
}

function releaseHome(home: string, scope: Scope) {
  keptHomes.delete(home);
  scope.homes.delete(home);
}

export class Terminal {
  readonly id: string;
  readonly name: string;
  readonly artifacts: string;
  readonly command: string[];
  // fixme: placeholder copy
  /** Default timeout for waits, locators and assertions, in milliseconds. */
  timeout: number;
  private readonly connection: Connection;
  private readonly engine: Engine;
  private readonly scope: Scope;
  private readonly slowMo: number;
  private readonly videoMode: string;
  private geometry: Geometry | null = null;
  private shots = 0;
  private clips = 0;
  private closing: Promise<{ video?: string; profile?: string }> | null = null;
  private home: string | null = null;
  private readonly options: LaunchOptions;
  private readonly cwd: string;
  private resumeState: ResumeState | null = null;
  private resumed: Promise<Terminal> | null = null;
  private capturing = false;
  // fixme: placeholder copy
  /** What this terminal supports, after presets are applied. */
  readonly capabilities: ReturnType<typeof resolveCapabilities>;

  static {
    internals.read = async (terminal, op, params) => {
      if (op === "resume") {
        terminal.needResume();
        if (terminal.closing) return { ...(await terminal.resumeInfo()) } as Read;
      }
      try {
        return await terminal.tag(terminal.connection.request(op, params));
      } catch (error) {
        // A resume read held when the terminal closes answers with the record kept at close.
        if (op !== "resume" || !terminal.closing) throw error;
        return { ...(await terminal.resumeInfo()) } as Read;
      }
    };
  }

  private constructor(options: LaunchOptions, scope: Scope, home?: string) {
    this.scope = scope;
    this.options = options;
    this.id = newId();
    this.command = argv(options.command);
    this.name = safeName(options.name ?? label(this.command));
    this.artifacts = path.resolve(options.artifacts ?? scope.artifacts);
    this.timeout = options.timeout ?? settings.timeout;
    this.slowMo = options.slowMo ?? settings.slowMo;
    const env: Record<string, string> = {};
    const removed: string[] = [];
    for (const [key, value] of Object.entries(options.env ?? {})) {
      if (value === undefined) removed.push(key);
      else env[key] = value;
    }
    if (options.isolate) {
      this.home = home ?? fs.mkdtempSync(path.join(this.artifacts, `.home-${this.name}-`));
      Object.assign(env, {
        HOME: this.home,
        XDG_CONFIG_HOME: path.join(this.home, ".config"),
        XDG_DATA_HOME: path.join(this.home, ".local", "share"),
        XDG_STATE_HOME: path.join(this.home, ".local", "state"),
        XDG_CACHE_HOME: path.join(this.home, ".cache"),
        ZDOTDIR: this.home,
      });
    }
    this.videoMode = options.record ? "on" : settings.video;
    const record =
      typeof options.record === "string"
        ? path.resolve(options.record)
        : this.videoMode !== "off"
          ? this.file("mp4")
          : undefined;
    const profile = typeof options.profile === "string" ? path.resolve(options.profile) : options.profile || settings.profile ? this.file("profile.json") : undefined;
    const headed = options.headed ?? settings.headed;
    this.capabilities = resolveCapabilities(options.capabilities ?? (settings.capabilities as CapabilitiesOption | undefined));
    const requested = options.theme ?? settings.theme ?? "dark";
    const synced = syncTheme(requested);
    this.cwd = options.cwd ? path.resolve(options.cwd) : process.cwd();
    const config: EngineConfig = {
      command: this.command,
      cwd: this.cwd,
      env,
      cols: options.cols ?? 100,
      rows: options.rows ?? 30,
      fontSize: options.fontSize ?? synced?.fontSize ?? 13,
      scale: options.scale ?? 2,
      padding: options.padding ?? 8,
      theme: synced?.theme ?? requested,
      headed,
      stdio: true,
      listen: socketPath(this.id),
      record,
      holdVideo: this.videoMode === "retain-on-failure",
      fps: options.fps ?? 30,
      overlay: options.overlay ?? true,
      titleBar: options.titleBar ?? settings.titleBar,
      profile,
      keepAlive: false,
      cursor: options.cursor ?? true,
      title: options.name ? `testingterm — ${options.name}` : undefined,
      visible: options.visible ?? true,
      outputDelay: options.outputDelay ?? 0,
      capabilities: this.capabilities,
    };
    const saved: Record<string, string | undefined> = {};
    for (const key of removed) {
      saved[key] = process.env[key];
      delete process.env[key];
    }
    try {
      this.engine = startEngine(config);
    } finally {
      for (const [key, value] of Object.entries(saved)) if (value !== undefined) process.env[key] = value;
    }
    this.connection = this.engine.connection;
    const instance: InstanceRecord = {
      id: this.id,
      name: this.name,
      pid: this.engine.process.pid ?? 0,
      programPid: null,
      socket: config.listen!,
      command: this.command,
      cwd: config.cwd!,
      cols: config.cols,
      rows: config.rows,
      createdAt: Date.now(),
      owner: "script",
      ownerPid: process.pid,
      artifacts: this.artifacts,
      headed,
    };
    writeInstance(instance);
    this.connection.request("info").then(
      ({ programPid }) => {
        if (!this.closing && typeof programPid === "number") writeInstance({ ...instance, programPid });
      },
      () => {},
    );
    this.engine.process.once("exit", () => removeInstance(this.id));
  }

  // fixme: placeholder copy
  /** Start a program in a new terminal. See {@link launch}. */
  static launch(options: LaunchOptions = {}): Terminal {
    return Terminal.start(options, currentScope());
  }

  private static start(options: LaunchOptions, scope: Scope, home?: string): Terminal {
    fs.mkdirSync(path.resolve(options.artifacts ?? scope.artifacts), { recursive: true });
    const terminal = new Terminal(options, scope, home);
    scope.terminals.add(terminal);
    return terminal;
  }

  private file(extension: string, stem?: string): string {
    return path.join(this.artifacts, `${stem ?? `${this.name}-${this.id}`}.${extension}`);
  }

  private step(action: string) {
    this.scope.steps.push({ at: Date.now() - this.scope.started, action, terminal: this.name });
  }

  private tag<T>(promise: Promise<T>): Promise<T> {
    return promise.catch((error: unknown) => {
      if (error && typeof error === "object") (error as { terminal?: Terminal }).terminal ??= this;
      throw error;
    });
  }

  private async act<T extends Reply>(op: string, params: Record<string, unknown>, action: string): Promise<T> {
    this.step(action);
    const reply = await this.tag(this.connection.request<T>(op, params));
    if (this.slowMo > 0) await sleep(this.slowMo);
    return reply;
  }

  private async geometryInfo(): Promise<Geometry> {
    if (!this.geometry) this.geometry = (await this.connection.request("info")) as unknown as Geometry;
    return this.geometry;
  }

  // fixme: placeholder copy
  /**
   * The engine's process id (`pid`), the program's process id (`programPid`, null once the program has exited),
   * sizes, and the paths of the videos being recorded (`recordings`). Use `programPid` or {@link processes} to find the
   * program instead of `ps` or `pgrep`.
   */
  async info(): Promise<Record<string, unknown>> {
    const { id: _, ok: __, ...rest } = await this.connection.request("info");
    return rest;
  }

  // fixme: placeholder copy
  /**
   * The program and all its live descendants, the program first and then breadth first (at most 1024).
   * Empty once the program has exited.
   */
  async processes(): Promise<ProcessInfo[]> {
    return (await this.connection.request<{ processes: ProcessInfo[] } & Reply>("processes")).processes;
  }

  // fixme: placeholder copy
  /** Read the visible screen: text, lines, cursor, title and terminal modes. */
  async screen(): Promise<Screen> {
    const { id: _, ok: __, version: ___, ...screen } = await this.connection.request("screen");
    return screen as unknown as Screen;
  }

  // fixme: placeholder copy
  /** The visible screen as plain text. */
  async text(): Promise<string> {
    return (await this.screen()).text;
  }

  // fixme: placeholder copy
  /**
   * The clipboard's text/plain: what the program last copied with OSC 52 or OSC 5522 (or what {@link setClipboard} put
   * there), or null if nothing was copied. Empty when the clipboard holds no text, like an image alone.
   */
  async clipboard(): Promise<string | null> {
    return (await this.connection.request<{ text: string | null } & Reply>("clipboard")).text;
  }

  // fixme: placeholder copy
  /** Every representation on the clipboard by MIME type, including what the program wrote with OSC 5522. Empty if nothing was copied. */
  async clipboardData(): Promise<Record<string, Uint8Array>> {
    const { data } = await this.connection.request<{ data: { mime: string; data: string }[] } & Reply>("clipboard", { data: true });
    return Object.fromEntries(data.map((entry) => [entry.mime, new Uint8Array(Buffer.from(entry.data, "base64"))]));
  }

  // fixme: placeholder copy
  /**
   * Replace the terminal's in-memory clipboard. A string is text/plain; an object holds one representation per MIME
   * type, like `{ "image/png": png, "text/plain": "shot.png" }`. Programs read it with OSC 52 (text only, needs
   * `clipboardRead`) or OSC 5522, and {@link paste} with no text pastes it.
   */
  async setClipboard(contents: string | Record<string, string | Uint8Array>): Promise<void> {
    if (typeof contents === "string") {
      await this.act("clipboard", { text: contents }, `set clipboard to ${contents.length} chars`);
      return;
    }
    const data = Object.entries(contents).map(([mime, value]) => ({ mime, data: Buffer.from(value).toString("base64") }));
    await this.act("clipboard", { data }, `set clipboard to ${data.map((d) => d.mime).join(", ") || "nothing"}`);
  }

  private needResume() {
    // fixme: placeholder copy
    if (!this.capabilities.programResume) throw new Error("program resume is off; launch with capabilities: { programResume: true }");
  }

  private async resumeInfo(): Promise<ResumeState> {
    this.needResume();
    if (this.closing) {
      await this.closing;
      return this.resumeState ?? { record: null, reports: [] };
    }
    const { record, reports } = await this.tag(this.connection.request<ResumeState & Reply>("resume"));
    return { record, reports };
  }

  // fixme: placeholder copy
  /**
   * The program's current OSC 7577 resume record, or null. After {@link close} it is the record the terminal held when it
   * closed: reports sent after the hangup (in a SIGHUP handler) are not seen, like in a real terminal that has quit.
   * Needs `capabilities: { programResume: true }`.
   */
  async resumeRecord(): Promise<ResumeRecord | null> {
    return (await this.resumeInfo()).record;
  }

  // fixme: placeholder copy
  /** Every OSC 7577 report the program sent, oldest first (the last 1000), with what the terminal did with each. */
  async resumeReports(): Promise<ResumeReport[]> {
    return (await this.resumeInfo()).reports;
  }

  // fixme: placeholder copy
  /**
   * What the program reports it is doing with OSC 7501, the Program Status Protocol (pixel's `setStatus`): one record
   * per id, the root record (`id: null`) first. A record without an `app` shows its nearest ancestor's. A
   * `state=clear` report removes its record and every record beneath it; the program's exit and a new shell prompt
   * drop `working` and `blocked` records, and a full reset drops all. Wait for one with `expect(term).toHaveStatus(...)`.
   */
  async status(): Promise<StatusRecord[]> {
    return (await this.connection.request<{ records: StatusRecord[] } & Reply>("status")).records;
  }

  // fixme: placeholder copy
  /** Every OSC 7501 report the program sent, oldest first (the last 1000), with when it arrived and what the terminal did with it. */
  async statusReports(): Promise<StatusReport[]> {
    return (await this.connection.request<{ reports: StatusReport[] } & Reply>("status", { reports: true })).reports;
  }

  // fixme: placeholder copy
  /**
   * Close the terminal the way a terminal quits (the record is kept), then start the program's resume command in a
   * new terminal with the same options, in the record's working directory. An isolated terminal keeps its HOME.
   * `options` override the original launch options; an explicit `cwd` wins over the record's. Resumes once:
   * later calls return the same terminal.
   */
  resume(options: LaunchOptions = {}): Promise<Terminal> {
    this.resumed ??= this.startResumed(options).catch((error: unknown) => {
      this.resumed = null;
      throw error;
    });
    return this.resumed;
  }

  private async startResumed(options: LaunchOptions): Promise<Terminal> {
    this.needResume();
    const explicitCwd = options.cwd === undefined ? undefined : path.resolve(options.cwd);
    if (!this.closing) resumeTarget(await this.resumeInfo(), this.cwd, explicitCwd);
    await this.close();
    const { argv: command, cwd } = resumeTarget(this.resumeState ?? { record: null, reports: [] }, this.cwd, explicitCwd);
    // An explicit video or profile path would be overwritten, so the resumed terminal saves new ones in the artifacts folder.
    const fresh = (value: boolean | string | undefined) => (typeof value === "string" ? true : value);
    const merged: LaunchOptions = { ...this.options, record: fresh(this.options.record), profile: fresh(this.options.profile), name: this.name, ...options, command, cwd };
    const home = merged.isolate && this.home ? this.home : undefined;
    const terminal = Terminal.start(merged, this.scope, home);
    if (home) releaseHome(home, this.scope);
    return terminal;
  }

  // fixme: placeholder copy
  /** Every line the program printed, including lines scrolled off the top. */
  async scrollback(): Promise<string> {
    return (await this.connection.request<{ text: string }>("scrollback")).text;
  }

  // fixme: placeholder copy
  /** The screen as rows of styled spans with colors and attributes, for checking how text looks. */
  async styles(): Promise<StyledSpan[][]> {
    const rows = (await this.connection.request<{ styles: StyledSpan[][] }>("screen", { styles: true })).styles;
    return rows.map((spans) => {
      const trimmed = [...spans];
      while (trimmed.length && !trimmed.at(-1)!.text.trim() && Object.keys(trimmed.at(-1)!).length === 2) trimmed.pop();
      if (trimmed.length && Object.keys(trimmed.at(-1)!).length === 2) trimmed[trimmed.length - 1] = { ...trimmed.at(-1)!, text: trimmed.at(-1)!.text.trimEnd() };
      return trimmed;
    });
  }

  // fixme: placeholder copy
  /** Type text like a person at a keyboard. `\n` presses Enter. `delay` waits that many ms between characters, not after the last. */
  async type(text: string, options: { delay?: number } = {}): Promise<void> {
    await this.act("type", { text, delay: options.delay ?? 0 }, `type ${JSON.stringify(text)}`);
  }

  // fixme: placeholder copy
  /** Press keys: "Enter", "ctrl+c", "shift+Tab", "Up", "F5", "a". Pass several to press them in order. */
  async press(keys: string | string[], options: { count?: number } = {}): Promise<void> {
    const list = Array.isArray(keys) ? keys : [keys];
    await this.act("press", { keys: list, count: options.count ?? 1 }, `press ${list.join(" ")}${options.count ? ` ×${options.count}` : ""}`);
  }

  // fixme: placeholder copy
  /**
   * Press a key and keep it held until {@link keyUp}: "c", "ctrl+c", or a modifier alone, "shift". A chord's modifiers go
   * down first, each as its own event. Modifiers held this way also apply to {@link press} and the mouse, not to {@link type}.
   * The key does not repeat while held.
   */
  async keyDown(key: string): Promise<void> {
    await this.act("keyDown", { key }, `hold ${key}`);
  }

  // fixme: placeholder copy
  /**
   * Release a key held with {@link keyDown}, then the chord's modifiers that no other held key needs. The release is encoded with the modes in effect
   * now: only a program that has kitty key event reporting on receives it. To release in another order, release the keys
   * one by one: `keyUp("ctrl")`, then `keyUp("c")`.
   */
  async keyUp(key: string): Promise<void> {
    await this.act("keyUp", { key }, `release ${key}`);
  }

  // fixme: placeholder copy
  /**
   * Paste text, wrapped in bracketed paste when the program asked for it. Without text, press the terminal's paste
   * shortcut: a program that turned on kitty paste events (mode 5522) gets a paste event listing the clipboard's MIME
   * types, anything else gets the clipboard's text (nothing when it has none).
   */
  async paste(text?: string): Promise<void> {
    if (text === undefined) await this.act("paste", {}, "paste the clipboard");
    else await this.act("paste", { text }, `paste ${text.length} chars`);
  }

  // fixme: placeholder copy
  /**
   * Stand in for an input method (Japanese, Chinese, Korean, dead keys) composing text: the terminal draws `text`
   * underlined at the cursor and the program receives nothing. Call it again to replace the text; `""` ends the
   * composition without sending anything. While it lasts, {@link press} sends what Ghostty sends for keys an input method
   * holds (nothing, except plain modifiers in kitty's report-all mode), and {@link type} commits: it ends the
   * composition and sends its text. A real input method usually commits on Enter, which a test does with `type()`.
   */
  async compose(text: string): Promise<void> {
    await this.act("compose", { text }, text ? `compose ${JSON.stringify(text)}` : "end composition");
  }

  private point(point: Point): Record<string, unknown> {
    return "col" in point ? { x: point.col, y: point.row, unit: "cell" } : { x: point.x, y: point.y };
  }

  private describePoint(point: Point): string {
    return "col" in point ? `cell ${point.col},${point.row}` : `${Math.round(point.x)},${Math.round(point.y)}`;
  }

  // fixme: placeholder copy
  /**
   * Click at a point in screenshot pixels, or at a cell with `{ col, row }`. Only programs that turned on mouse reporting see clicks.
   * Like a real terminal, the press and the release are separate writes 5ms apart; with `count`, each next click follows the last release after 50ms.
   * Resolves once the last release is sent.
   */
  async click(point: Point, options: ClickOptions = {}): Promise<{ sent: boolean }> {
    return this.act("mouse", { action: "click", ...this.point(point), button: options.button, count: options.count ?? 1, mods: options.modifiers }, `click ${this.describePoint(point)}`);
  }

  // fixme: placeholder copy
  /** Double click at a point: two clicks, the second pressed 50ms after the first is released. */
  async dblclick(point: Point, options: Omit<ClickOptions, "count"> = {}): Promise<{ sent: boolean }> {
    return this.click(point, { ...options, count: 2 });
  }

  // fixme: placeholder copy
  /** Move the mouse to a point (hover). */
  async move(point: Point): Promise<void> {
    await this.act("mouse", { action: "move", ...this.point(point) }, `move ${this.describePoint(point)}`);
  }

  // fixme: placeholder copy
  /** Press a mouse button down at a point. */
  async down(point: Point, options: { button?: ClickOptions["button"] } = {}): Promise<void> {
    await this.act("mouse", { action: "down", ...this.point(point), button: options.button }, `mouse down ${this.describePoint(point)}`);
  }

  // fixme: placeholder copy
  /** Release a mouse button at a point. */
  async up(point: Point, options: { button?: ClickOptions["button"] } = {}): Promise<void> {
    await this.act("mouse", { action: "up", ...this.point(point), button: options.button }, `mouse up ${this.describePoint(point)}`);
  }

  // fixme: placeholder copy
  /**
   * Drag from one point to another with a button held (left by default), moving in `steps` even moves (default 5, up to 10000).
   * Without `duration` the moves go 5ms apart. `duration` (ms, up to 600000) spreads them evenly over that time instead, like a person dragging,
   * for apps that do work per pointer event; a duration shorter than steps × 5ms sends them faster than the default.
   * Closing the terminal mid-drag drops the moves not sent yet and releases the button where the pointer is.
   */
  async drag(from: Point, to: Point, options: { steps?: number; duration?: number; button?: ClickOptions["button"]; modifiers?: ClickOptions["modifiers"] } = {}): Promise<void> {
    // fixme: placeholder copy
    if (options.steps !== undefined && !Number.isInteger(options.steps)) throw new Error(`drag steps must be a whole number, got ${options.steps}`);
    // fixme: placeholder copy
    if (options.duration !== undefined && !Number.isFinite(options.duration)) throw new Error(`drag duration must be a finite number of milliseconds, got ${options.duration}`);
    const timing = options.duration ? ` over ${options.duration}ms` : "";
    await this.act("drag", { from: this.point(from), to: this.point(to), steps: options.steps, duration: options.duration, button: options.button, mods: options.modifiers }, `drag ${this.describePoint(from)} to ${this.describePoint(to)}${timing}`);
  }

  // fixme: placeholder copy
  /** Scroll the mouse wheel. Positive lines scroll down, one notch per line, each its own write 5ms apart; `scroll(lines)` moves the history at once. */
  async wheel(lines: number, at?: Point): Promise<void> {
    const geometry = await this.geometryInfo();
    const point = at ?? { x: geometry.width / 2, y: (geometry.titleBarHeight + geometry.height) / 2 };
    await this.act("mouse", { action: "wheel", deltaY: lines, ...this.point(point) }, `wheel ${lines}`);
  }

  // fixme: placeholder copy
  /** Find text on the screen. The locator waits for the text before acting on it. */
  getByText(text: TextQuery, options: { exact?: boolean } = {}): Locator {
    return new Locator(this, text, options.exact ?? false, null);
  }

  // fixme: placeholder copy
  /** Every place `text` appears on the screen right now, with pixel and cell positions. */
  async find(text: TextQuery): Promise<Box[]> {
    return boxes(await this.connection.request("find", findParams(text)), text);
  }

  private wait(params: Record<string, unknown>, options: WaitOptions, action: string): Promise<Reply> {
    this.step(action);
    return this.tag(this.connection.request("wait", { ...params, timeout: options.timeout ?? this.timeout, scrollback: options.scrollback ?? false }));
  }

  // fixme: placeholder copy
  /** Wait until the text (or a regex match) is on the screen. Resolves with the matched text. */
  async waitForText(text: TextQuery, options: WaitOptions = {}): Promise<string> {
    const action = `wait for ${String(text)}`;
    if (text instanceof RegExp) {
      this.step(action);
      return (await this.tag(waitForMatch(this.connection, text, { timeout: options.timeout ?? this.timeout, scrollback: options.scrollback ?? false }))).match;
    }
    await this.wait({ text }, options, action);
    return String(text);
  }

  // fixme: placeholder copy
  /** Wait until the text is no longer on the screen. */
  async waitForGone(text: string, options: WaitOptions = {}): Promise<void> {
    await this.wait({ gone: text }, options, `wait for ${JSON.stringify(text)} to disappear`);
  }

  // fixme: placeholder copy
  /** Wait until the program has printed nothing for `ms` milliseconds. */
  async waitForIdle(ms = 100, options: WaitOptions = {}): Promise<void> {
    await this.wait({ idle: ms }, options, `wait for ${ms}ms of quiet`);
  }

  // fixme: placeholder copy
  /** Wait until the screen (text, colors, cursor and kitty graphics) has not changed for `ms` milliseconds. Useful after animations and spinners. */
  async waitForStable(ms = 150, options: WaitOptions = {}): Promise<void> {
    await this.wait({ stable: ms }, options, `wait for the screen to settle for ${ms}ms`);
  }

  // fixme: placeholder copy
  /** Wait until the window title contains `title`. */
  async waitForTitle(title: string, options: WaitOptions = {}): Promise<void> {
    await this.wait({ title }, options, `wait for title ${JSON.stringify(title)}`);
  }

  // fixme: placeholder copy
  /** Wait for the program to exit and return its exit code. */
  async waitForExit(options: WaitOptions = {}): Promise<ExitStatus> {
    const reply = await this.wait({ exit: true }, options, "wait for exit");
    return { exitCode: (reply.exitCode as number | null) ?? null, signal: (reply.signal as string | null) ?? null };
  }

  // fixme: placeholder copy
  /**
   * Wait for the program to open a file dialog, or return the oldest one already open. The terminal stands in for the
   * system's open-file and choose-folder dialogs: `osascript` scripts that `choose file` or `choose folder`,
   * `zenity --file-selection` and `kdialog --getopenfilename` / `--getexistingdirectory` come here instead of the desktop,
   * and calls without a file dialog go to the real tool. A file dialog the stand-in can't answer (a save dialog, an
   * unknown option, a script it can't follow) fails the program's call instead, and rejects this with its
   * `unsupported ...` message in its place in the order. Videos and the headed window draw the dialog; screenshots and
   * `pixels()` don't.
   *
   * ```js
   * await term.click(addFont);
   * const dialog = await term.fileDialog();
   * await dialog.choose("fixtures/Zork.ttf");
   * await term.waitForText("font added");
   * ```
   */
  async fileDialog(options: { timeout?: number } = {}): Promise<FileDialog> {
    this.step("wait for a file dialog");
    const reply = await this.tag(this.connection.request("dialog", { action: "wait", timeout: options.timeout ?? this.timeout }));
    const info = reply.dialog as Omit<FileDialog, "choose" | "cancel">;
    const answer = (params: Record<string, unknown>, action: string) => this.act("dialog", { dialog: info.id, ...params }, action).then(() => {});
    return {
      ...info,
      choose: (paths) => {
        const list = (Array.isArray(paths) ? paths : [paths]).map((p) => path.resolve(p));
        return answer({ action: "choose", paths: list }, `choose ${list.join(" ")}`);
      },
      cancel: () => answer({ action: "cancel" }, "cancel the file dialog"),
    };
  }

  // fixme: placeholder copy
  /** Save a PNG of the terminal exactly as a person would see it. */
  async screenshot(options: { path?: string; name?: string; cursor?: boolean } = {}): Promise<Shot> {
    const file = options.path ? path.resolve(options.path) : this.file("png", `${this.name}-${this.id}-${options.name ? safeName(options.name) : String(++this.shots).padStart(2, "0")}`);
    const reply = await this.connection.request<Shot & Reply>("screenshot", { path: file, cursor: options.cursor });
    this.scope.produced.push(file);
    this.step(`screenshot ${file}`);
    return { path: reply.path, width: reply.width, height: reply.height };
  }

  // fixme: placeholder copy
  /** Read the rendered frame as raw RGBA pixels, exactly what {@link screenshot} would save, without writing a file. */
  async pixels(options: PixelsOptions = {}): Promise<Pixels> {
    return toPixels(await this.connection.request<PixelsReply>("pixels", { region: regionParam(options.region), cursor: options.cursor }));
  }

  // fixme: placeholder copy
  /**
   * Run `action` and return every frame the terminal presented while it ran: the screen at the end of each synchronized
   * update (mode 2026) and after each batch of output outside one. A frame that lasted a few milliseconds is still there,
   * so a test can check that something was never shown. The action does its own waiting:
   *
   * ```js
   * const { frames } = await term.frames(async () => {
   *   await term.type("a");
   *   await term.waitForText("row: ok a");
   * });
   * expect(frames.filter((f) => f.text.includes("WRAPPED"))).toHaveLength(0);
   * ```
   */
  async frames<T>(action: () => Promise<T>, options: FramesOptions = {}): Promise<FramesResult<T>> {
    // fixme: placeholder copy
    if (this.capturing) throw new Error("frames() is already capturing on this terminal; await the first call before starting another");
    this.capturing = true;
    try {
      const pixels = options.pixels === true ? {} : options.pixels || undefined;
      const start = { action: "start", pixels: pixels && { region: regionParam(pixels.region), cursor: pixels.cursor }, maxFrames: options.maxFrames };
      await this.tag(this.connection.request("frames", start));
      let result: T;
      try {
        result = await action();
      } catch (error) {
        await this.connection.request("frames", { action: "stop" }).catch(() => {});
        throw error;
      }
      const reply = await this.tag(this.connection.request<{ capture: number; frames: { at: number; screen: Screen }[] } & Reply>("frames", { action: "stop" }));
      const frames = reply.frames.map(({ at, screen }, index): Frame => ({
        at,
        text: screen.text,
        screen,
        pixels: async () => {
          // fixme: placeholder copy
          if (!pixels) throw new Error("this frame has no pixels; pass { pixels: true } (or a region) to frames() to render every frame");
          return toPixels(await this.tag(this.connection.request<PixelsReply>("frames", { action: "pixels", capture: reply.capture, index })));
        },
      }));
      return { result, frames };
    } finally {
      this.capturing = false;
    }
  }

  // fixme: placeholder copy
  /**
   * Start recording a video, alongside any recording already running (like the one from `--video` or `record: true`).
   * Each recording has its own path and fps. Stop it with {@link stopRecording}.
   */
  async startRecording(options: { path?: string; fps?: number } = {}): Promise<{ path: string }> {
    const file = options.path ? path.resolve(options.path) : this.file("mp4", `${this.name}-${this.id}-${Date.now()}-${++this.clips}`);
    await this.connection.request("record", { action: "start", path: file, fps: options.fps });
    return { path: file };
  }

  // fixme: placeholder copy
  /**
   * Stop the recording at `path`, or without one the latest still running {@link startRecording} recording. Never stops
   * the video recorded from launch (`--video`, `record: true`); that one finishes when the terminal closes.
   * `droppedFrames` counts frames the encoder had no time for; the video shows the previous frame longer instead.
   */
  async stopRecording(file?: string): Promise<{ path: string; durationMs: number; droppedFrames: number }> {
    const reply = await this.connection.request<{ path: string; durationMs: number; droppedFrames: number } & Reply>("record", { action: "stop", path: file === undefined ? undefined : path.resolve(file) });
    this.scope.produced.push(reply.path);
    return { path: reply.path, durationMs: reply.durationMs, droppedFrames: reply.droppedFrames };
  }

  // fixme: placeholder copy
  /** Start a performance profile: program output, the CPU and memory of the program and of the terminal, and every action. */
  async startProfile(options: { path?: string } = {}): Promise<string> {
    const file = options.path ? path.resolve(options.path) : this.file("profile.json", `${this.name}-${this.id}-${Date.now()}`);
    await this.connection.request("profile", { action: "start", path: file });
    return file;
  }

  // fixme: placeholder copy
  /** Stop the profile and return its path. Open it at https://ui.perfetto.dev. */
  async stopProfile(): Promise<string> {
    const reply = await this.connection.request<{ path: string } & Reply>("profile", { action: "stop" });
    this.scope.produced.push(reply.path);
    return reply.path;
  }

  // fixme: placeholder copy
  /** Switch to another theme while the program runs: a name like "Dracula", or colors like `{ base: "Nord", background: "#000000" }`. Programs subscribed to color scheme reports (mode 2031) are told when it flips between dark and light. */
  async setTheme(theme: Theme): Promise<void> {
    await this.act("theme", { theme: syncTheme(theme)?.theme ?? theme }, `theme ${typeof theme === "string" ? theme : JSON.stringify(theme)}`);
  }

  // fixme: placeholder copy
  /** Change the grid size; the program gets SIGWINCH. */
  async resize(cols: number, rows: number): Promise<void> {
    this.geometry = null;
    await this.act("resize", { cols, rows }, `resize ${cols}x${rows}`);
  }

  // fixme: placeholder copy
  /** Change the font size (4 to 96 points) like cmd+plus/minus: the window keeps its pixel size, the cells change size and the grid is recomputed. The program gets SIGWINCH with the new cols/rows and cell pixel size. */
  async setFontSize(points: number): Promise<{ cols: number; rows: number; cellWidth: number; cellHeight: number }> {
    // fixme: placeholder copy
    if (typeof points !== "number" || !Number.isFinite(points)) throw new Error(`font size must be a finite number of points, got ${points}`);
    this.geometry = null;
    const { cols, rows, cellWidth, cellHeight } = await this.act<{ cols: number; rows: number; cellWidth: number; cellHeight: number } & Reply>("fontSize", { points }, `font size ${points}`);
    return { cols, rows, cellWidth, cellHeight };
  }

  // fixme: placeholder copy
  /** Send a signal to the program, like "SIGINT" or "SIGTERM". */
  async signal(signal: string): Promise<void> {
    await this.act("signal", { signal }, `signal ${signal}`);
  }

  // fixme: placeholder copy
  /** Tell the program the terminal gained or lost focus (if it asked to know). */
  async focus(focused = true): Promise<void> {
    await this.act("focus", { focused }, focused ? "focus" : "blur");
  }

  // fixme: placeholder copy
  /** Show or hide the terminal, like switching to another tab and back. Programs that asked for visibility reports (mode 2033) are told when it changes, and `CSI ? 998 n` answers with it. Only the reports change: rendering, screenshots, recordings and focus don't (call `focus(false)` too for a background tab). */
  async setVisible(visible: boolean): Promise<void> {
    // fixme: placeholder copy
    if (typeof visible !== "boolean") throw new Error(`setVisible takes true or false, got ${visible}`);
    await this.act("visibility", { visible }, visible ? "show" : "hide");
  }

  // fixme: placeholder copy
  /**
   * Put the terminal behind by `ms` milliseconds: the program's output is still read at once, so the program never blocks,
   * but applied `ms` later, in order. The screen, modes and replies to queries are all late; input is not, and is encoded with
   * the modes applied so far. A new delay also applies to output still held back, so 0 catches up at once.
   * When the program exits or the terminal is closed, everything held back is applied.
   */
  async setOutputDelay(ms: number): Promise<void> {
    await this.act("outputDelay", { ms }, `output delay ${ms}ms`);
  }

  // fixme: placeholder copy
  /** Scroll the terminal's own view into history (negative is up). Changes screenshots, not the program. */
  async scroll(lines: number): Promise<void> {
    await this.act("scroll", { lines }, `scroll ${lines}`);
  }

  // fixme: placeholder copy
  /**
   * Experimental: ask a coding agent (Claude Code or Codex, through ACP) to look at the terminal and check
   * something that is hard to assert in code. Throws when the agent says the check failed.
   */
  async verify(expectation: string, options: VerifyOptions = {}): Promise<VerifyResult> {
    const site = callSite();
    const { verify } = await import("./ai.ts");
    this.step(`verify ${JSON.stringify(expectation)}`);
    const result = await verify(this, expectation, options, this.scope, site);
    this.scope.produced.push(...result.artifacts);
    if (!result.pass && !options.soft) {
      // fixme: placeholder copy
      const error = new Error(`${result.error ? `verify could not run: ${result.error}` : `verify failed: ${expectation}\n${result.agent} says: ${result.reason}`}${result.artifacts.length ? `\nartifacts:\n  ${result.artifacts.join("\n  ")}` : ""}`);
      error.name = "VerifyError";
      throw error;
    }
    return result;
  }

  // fixme: placeholder copy
  /** Results that agents and other tools reported with `testingterm report`. */
  async reports(): Promise<unknown[]> {
    return (await this.connection.request<{ reports: unknown[] }>("reports")).reports;
  }

  // fixme: placeholder copy
  /** The socket other processes (the testingterm CLI, agents) use to reach this terminal. */
  get socket(): string {
    return socketPath(this.id);
  }

  async failureArtifacts(): Promise<string[]> {
    const files: string[] = [];
    try {
      files.push((await this.screenshot({ name: "failure" })).path);
      const text = this.file("txt", `${this.name}-${this.id}-failure`);
      fs.writeFileSync(text, await this.scrollback().catch(() => ""));
      files.push(text);
    } catch {}
    return files;
  }

  // fixme: placeholder copy
  /**
   * Stop the program and the terminal. Finishes every recording and the profile, and returns the paths of the video
   * recorded from launch and the profile. With program resume on, the resume record is kept as it was before the
   * hangup; reports the program sends while exiting are not seen.
   */
  close(options: { keepVideo?: boolean } = {}): Promise<{ video?: string; profile?: string }> {
    this.closing ??= (async () => {
      let summary: { video?: string; profile?: string } = {};
      try {
        const reply = await this.connection.request<{ video?: string; profile?: string; recordings?: string[]; resume?: ResumeState } & Reply>("close", { keepVideo: this.videoMode !== "retain-on-failure" || options.keepVideo === true });
        summary = { video: reply.video, profile: reply.profile };
        this.scope.produced.push(...(reply.recordings ?? []));
        this.resumeState = reply.resume ?? null;
      } catch (error) {
        if (!(error instanceof EngineError)) throw error;
      }
      this.connection.close();
      removeInstance(this.id);
      this.scope.terminals.delete(this);
      if (summary.video) this.scope.produced.push(summary.video);
      if (summary.profile) this.scope.produced.push(summary.profile);
      if (this.home && this.resumeState?.record) keepHome(this.home, this.scope);
      else if (this.home) fs.rmSync(this.home, { recursive: true, force: true });
      return summary;
    })();
    return this.closing;
  }

}

shareInstanceof(Terminal, "Terminal");
