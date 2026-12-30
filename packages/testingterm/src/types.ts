import type { GhosttyTheme, RexTheme } from "./themes.gen.ts";

export type { GhosttyTheme, RexTheme };

// fixme: placeholder copy
/**
 * testingterm's own "dark" and "light", any Ghostty or Rex theme by name (case and spaces don't matter),
 * or "ghostty" / "rex" to use the theme your Ghostty config or Rex settings pick (add ":light" or ":dark" to choose one side).
 */
export type ThemeName = "dark" | "light" | "ghostty" | "ghostty:light" | "ghostty:dark" | "rex" | "rex:light" | "rex:dark" | GhosttyTheme | RexTheme | (string & {});

// fixme: placeholder copy
/** Colors for the terminal as #rrggbb. Anything left out comes from `base`. */
export interface ThemeColors {
  // fixme: placeholder copy
  /** The theme to start from. Default: dark. */
  base?: ThemeName;
  background?: string;
  foreground?: string;
  cursor?: string;
  // fixme: placeholder copy
  /** Color of the character under a block cursor. */
  cursorText?: string;
  // fixme: placeholder copy
  /** ANSI colors: an array for 0, 1, 2, ... or an object like `{ 1: "#ff0000", 208: "#ff8700" }` for any of the 256. */
  palette?: string[] | Record<number, string>;
}

export type Theme = ThemeName | ThemeColors;

// fixme: placeholder copy
/**
 * Terminals to imitate:
 * - full: everything testingterm supports (default)
 * - xterm: no kitty keyboard, graphics or clipboard, no synchronized output, XTVERSION answers XTerm(414)
 * - apple-terminal: 256 colors, no kitty protocols, clipboard, hyperlinks, synchronized output or XTVERSION
 * - tmux: TERM=tmux-256color, no kitty protocols, XTVERSION answers tmux 3.8
 * - basic: TERM=xterm, 16 colors, few extras
 * - dumb: TERM=dumb, no colors, no mouse, no alternate screen
 */
export type CapabilityPreset = "full" | "xterm" | "apple-terminal" | "tmux" | "basic" | "dumb";

// fixme: placeholder copy
/**
 * What the terminal supports, to test how a program behaves in other terminals. A disabled feature behaves
 * like a terminal without it: requests to turn it on are ignored and queries say it isn't supported.
 */
export interface Capabilities {
  // fixme: placeholder copy
  /** Start from a preset, then apply the other fields. Default: full. */
  preset?: CapabilityPreset;
  // fixme: placeholder copy
  /** The TERM the program sees. Default depends on colors: xterm-256color, xterm, or dumb. */
  term?: string;
  // fixme: placeholder copy
  /**
   * The terminal's answer to XTVERSION (`CSI > q`), the text inside `DCS > | ... ST`. An empty string means no answer.
   * Default: what the preset's terminal answers; `ghostty <version>` for full, none for apple-terminal, basic and dumb.
   */
  xtversion?: string;
  // fixme: placeholder copy
  /** Colors the terminal can show. Fewer colors are approximated, like a real terminal would; COLORTERM is set only for truecolor. */
  colors?: "truecolor" | 256 | 16 | 8 | "none";
  mouse?: boolean;
  bracketedPaste?: boolean;
  focusEvents?: boolean;
  synchronizedOutput?: boolean;
  alternateScreen?: boolean;
  kittyKeyboard?: boolean;
  kittyGraphics?: boolean;
  // fixme: placeholder copy
  /** OSC 52 clipboard writes. They go to the terminal's own in-memory clipboard, never the system one. */
  clipboard?: boolean;
  // fixme: placeholder copy
  /** Answer OSC 52 read queries with the in-memory clipboard. Default: false, like terminals that refuse reads (queries get no reply). */
  clipboardRead?: boolean;
  // fixme: placeholder copy
  /**
   * The kitty clipboard protocol (OSC 5522): programs list, read and write the clipboard by MIME type, and with mode
   * 5522 on, {@link Terminal.paste} with no text sends a paste event instead of bracketed paste. A request for just the
   * list of types and a read after a paste event are always answered; other reads need `clipboardRead` and are refused with EPERM
   * without it. Default: on in full (Ghostty has it), off in the other presets.
   */
  kittyClipboard?: boolean;
  // fixme: placeholder copy
  /**
   * Act as an OSC 7577 (Program Resume Protocol) terminal: give the program a fresh `OSC7577_TOKEN`, check its
   * resume reports, and keep the record for {@link Terminal.resume}. Default: false, and the program never sees a token,
   * even one in testingterm's own environment.
   */
  programResume?: boolean;
  // fixme: placeholder copy
  /**
   * Answer the OSC 7501 (Program Status Protocol) support query, `OSC 7501 ; ?`, so a program that asks before
   * reporting learns it can. Reports are recorded either way; see {@link Terminal.status}. Default: on in full, off in
   * the other presets.
   */
  programStatus?: boolean;
  // fixme: placeholder copy
  /** OSC 8 links. */
  hyperlinks?: boolean;
  // fixme: placeholder copy
  /** Setting the window title. */
  title?: boolean;
  // fixme: placeholder copy
  /** Grapheme clustering (mode 2027), which decides how wide emoji and combined characters are. */
  graphemes?: boolean;
  // fixme: placeholder copy
  /**
   * The most bytes the terminal writes to the program's pty in one write(), so a big paste or clipboard reply arrives
   * in as many reads as it would there. 0 writes everything at once. Default: 64 in full (Ghostty's), 128 in xterm,
   * 16384 in tmux, 0 in the other presets.
   */
  writeSize?: number;
}

export type CapabilitiesOption = CapabilityPreset | Capabilities;

// fixme: placeholder copy
/** When to keep a video of the terminal. */
export type VideoMode = "on" | "off" | "retain-on-failure";

export interface LaunchOptions {
  // fixme: placeholder copy
  /** The program to run. A string runs through `sh -c`; an array runs the program directly. Default: your shell. */
  command?: string | string[];
  // fixme: placeholder copy
  /** Working directory for the program. Default: the current directory. */
  cwd?: string;
  // fixme: placeholder copy
  /** Extra environment variables. `undefined` removes a variable. */
  env?: Record<string, string | undefined>;
  // fixme: placeholder copy
  /** Columns in the terminal grid. Default: 100. */
  cols?: number;
  // fixme: placeholder copy
  /** Rows in the terminal grid. Default: 30. */
  rows?: number;
  // fixme: placeholder copy
  /** Font size in points, 4 to 96. Default: 13. */
  fontSize?: number;
  // fixme: placeholder copy
  /** Pixel density of screenshots and videos (2 is retina). Default: 2. */
  scale?: number;
  // fixme: placeholder copy
  /** Space around the grid in points. Default: 8. */
  padding?: number;
  // fixme: placeholder copy
  /** A theme name like "Dracula" or "Catppuccin Mocha" (see `themes`), or custom colors. Default: dark. */
  theme?: Theme;
  // fixme: placeholder copy
  /** What the terminal supports: a preset like "apple-terminal" or "dumb", or individual features like `{ mouse: false, colors: 256 }`. Default: full. */
  capabilities?: CapabilitiesOption;
  // fixme: placeholder copy
  /** Show the terminal in a window so a person can watch. Default: false, or true under `testingterm run --headed`. */
  headed?: boolean;
  // fixme: placeholder copy
  /** Wait this many milliseconds after every action, to make headed runs and videos easier to follow. */
  slowMo?: number;
  // fixme: placeholder copy
  /** Record a video from launch. `true` saves it in the artifacts folder; a string is the file path. */
  record?: boolean | string;
  // fixme: placeholder copy
  /** Frames per second for videos. Default: 30. */
  fps?: number;
  // fixme: placeholder copy
  /** Draw the mouse pointer, clicks and key presses into videos and the headed window. Default: true. */
  overlay?: boolean;
  // fixme: placeholder copy
  /** Draw a bar with the window title above the grid, in screenshots, `pixels()`, videos and the headed window. It makes the image taller and moves the grid down. Default: false, or true under `testingterm run --title-bar`. */
  titleBar?: boolean;
  // fixme: placeholder copy
  /** Record a performance profile from launch. `true` saves it in the artifacts folder; a string is the file path. */
  profile?: boolean | string;
  // fixme: placeholder copy
  /** Default timeout in milliseconds for waits, locators and assertions. Default: 5000. */
  timeout?: number;
  // fixme: placeholder copy
  /** Folder for screenshots, videos and profiles. Default: the run's artifacts folder. */
  artifacts?: string;
  // fixme: placeholder copy
  /** Name used in artifact file names and `testingterm ls`. */
  name?: string;
  // fixme: placeholder copy
  /** Run the program with a fresh, empty HOME so user config can't change the result. Default: false. */
  isolate?: boolean;
  // fixme: placeholder copy
  /** Draw the cursor in screenshots. Default: true. */
  cursor?: boolean;
  // fixme: placeholder copy
  /** Start hidden, like a background tab that was never shown: visibility reports (mode 2033) say hidden until `setVisible(true)`. Only the reports change; rendering, screenshots and focus don't. Default: true. */
  visible?: boolean;
  // fixme: placeholder copy
  /** Apply the program's output this many milliseconds after reading it, like a terminal that is behind. See {@link Terminal.setOutputDelay}. Default: 0. */
  outputDelay?: number;
}

// fixme: placeholder copy
/** What an accepted OSC 7577 report told the terminal: how to bring the program back. */
export interface ResumeRecord {
  // fixme: placeholder copy
  /** The process that owns the record. */
  pid: number;
  // fixme: placeholder copy
  /** When the report was made, in seconds since the Unix epoch. */
  time: number;
  // fixme: placeholder copy
  /** The command that resumes the program. */
  argv: string[];
  // fixme: placeholder copy
  /** The report's `cwd`, or the owner's working directory when the report was accepted, or null if neither was known. */
  cwd: string | null;
}

// fixme: placeholder copy
/**
 * One OSC 7577 sequence the program sent, and what the terminal did with it:
 * - accepted: it became the record
 * - cleared: a `clear=1` report removed the owner's record
 * - rejected: it passed the mac and time checks but broke a rule, so the owner's record was removed
 * - ignored: it had no effect (wrong mac, time out of the window, cut off, too long)
 */
export interface ResumeReport {
  verdict: "accepted" | "cleared" | "rejected" | "ignored";
  // fixme: placeholder copy
  /** Why it was rejected or ignored. */
  reason?: string;
  pid?: number;
  time?: number;
  argv?: string[];
  cwd?: string;
}

// fixme: placeholder copy
/** What the program last reported with OSC 7501 for one id: what it is doing, so a tab could show it. */
export interface StatusRecord {
  // fixme: placeholder copy
  /** The record's id, like "agents/abc", or null for the program's root record. */
  id: string | null;
  state: "idle" | "working" | "done" | "blocked" | "error";
  // fixme: placeholder copy
  /** What a blocked program waits for. */
  kind: "permission" | "question" | "auth" | null;
  // fixme: placeholder copy
  /** Percent done, 0 to 100, while working or blocked. */
  progress: number | null;
  app: string | null;
  // fixme: placeholder copy
  /** Decoded from the report's base64. */
  title: string | null;
  // fixme: placeholder copy
  /** Decoded from the report's base64. */
  msg: string | null;
}

// fixme: placeholder copy
/**
 * One OSC 7501 sequence the program sent, and what the terminal did with it:
 * - accepted: it became the record for its id
 * - cleared: a `state=clear` report removed the record for its id and every record beneath it (every record without an id)
 * - ignored: it had no effect (no state or an unknown one, a bad id, bad base64 or text, a broken size limit, cut
 *   off). Unknown keys and values a state doesn't take are skipped without ignoring the report.
 */
export interface StatusReport {
  // fixme: placeholder copy
  /** When the terminal read it, in milliseconds since the Unix epoch. */
  at: number;
  verdict: "accepted" | "cleared" | "ignored";
  // fixme: placeholder copy
  /** Why it was ignored. */
  reason?: string;
  // fixme: placeholder copy
  /** The report as sent, between `ESC ] 7501 ;` and its terminator. */
  body: string;
  // fixme: placeholder copy
  /** What an accepted or cleared report said, decoded. A clear has `state: "clear"`. */
  record?: Omit<StatusRecord, "state"> & { state: StatusRecord["state"] | "clear" };
}

export interface Cursor {
  col: number;
  row: number;
  visible: boolean;
}

// fixme: placeholder copy
/**
 * Uncommitted input method text (set with {@link Terminal.compose}) where the terminal draws it: at the cursor, shifted
 * left when it would run past the right edge.
 */
export interface Composition {
  text: string;
  col: number;
  row: number;
  // fixme: placeholder copy
  /** Cells it covers on screen. */
  width: number;
}

export interface Screen {
  // fixme: placeholder copy
  /** The visible screen as text, trailing blank lines removed. */
  text: string;
  // fixme: placeholder copy
  /** One string per row, trailing spaces removed. */
  lines: string[];
  cols: number;
  rows: number;
  cursor: Cursor | null;
  // fixme: placeholder copy
  /**
   * The input method's uncommitted text, or null when nothing is composing (or the cursor is scrolled out of view,
   * where the terminal doesn't draw it). It is never part of `text` or `lines`: the program didn't print it.
   */
  composition: Composition | null;
  title: string;
  // fixme: placeholder copy
  /** Whether the program switched to the alternate screen (full screen apps do). */
  altScreen: boolean;
  // fixme: placeholder copy
  /** Whether the program asked for mouse events. Clicks do nothing when it didn't. */
  mouseTracking: boolean;
  bracketedPaste: boolean;
  // fixme: placeholder copy
  /** Whether the program turned on kitty clipboard paste events (mode 5522). */
  pasteEvents: boolean;
  // fixme: placeholder copy
  /** Kitty keyboard protocol flags the program enabled (0 when off). */
  kittyKeyboard: number;
  // fixme: placeholder copy
  /** Whether the program asked for visibility reports (mode 2033). */
  visibilityReports: boolean;
  exited: boolean;
  exitCode: number | null;
  signal: string | null;
}

export interface StyledSpan {
  text: string;
  col: number;
  fg?: string;
  bg?: string;
  bold?: boolean;
  italic?: boolean;
  faint?: boolean;
  underline?: boolean;
  strikethrough?: boolean;
  inverse?: boolean;
}

export interface Box {
  // fixme: placeholder copy
  /** Pixel rectangle in screenshot coordinates. */
  x: number;
  y: number;
  w: number;
  h: number;
  center: { x: number; y: number };
  row: number;
  col: number;
  // fixme: placeholder copy
  /** Width in cells. */
  width: number;
  text: string;
}

export interface Shot {
  path: string;
  width: number;
  height: number;
}

// fixme: placeholder copy
/** A live process in the program's tree: its pid, its parent's pid and its short name (like `node`). */
export interface ProcessInfo {
  pid: number;
  ppid: number;
  name: string;
}

export interface ExitStatus {
  exitCode: number | null;
  signal: string | null;
}

export interface ClickOptions {
  button?: "left" | "right" | "middle";
  // fixme: placeholder copy
  /** Click this many times, 50ms from one click's release to the next press, so the program sees a double (or triple) click. Default: 1. */
  count?: number;
  modifiers?: Array<"shift" | "ctrl" | "alt" | "cmd">;
}

// fixme: placeholder copy
/** A point in screenshot pixels, or a cell with `{ col, row }`. */
export type Point = { x: number; y: number } | { col: number; row: number };

// fixme: placeholder copy
/** A rectangle in screenshot pixels. A {@link Box} from `find()` or `box()` fits. */
export interface Region {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PixelsOptions {
  // fixme: placeholder copy
  /** Only return this rectangle of the frame, in screenshot pixels. Default: the whole frame. */
  region?: Region;
  // fixme: placeholder copy
  /** Draw the cursor. Default: the terminal's `cursor` option. */
  cursor?: boolean;
}

export interface Pixels {
  // fixme: placeholder copy
  /** Left edge in screenshot pixels: the region's `x`, or 0 for the whole frame. */
  x: number;
  // fixme: placeholder copy
  /** Top edge in screenshot pixels: the region's `y`, or 0 for the whole frame. */
  y: number;
  width: number;
  height: number;
  // fixme: placeholder copy
  /** Row by row, 4 bytes (r, g, b, a) per pixel, starting at the top left of this rectangle. */
  rgba: Uint8Array;
  // fixme: placeholder copy
  /** The `[r, g, b, a]` of a pixel, by screenshot coordinates (the same ones `click()` takes). */
  at(x: number, y: number): [r: number, g: number, b: number, a: number];
}

export interface FramesOptions {
  // fixme: placeholder copy
  /**
   * Also render every frame as it is captured, so `frame.pixels()` can read it later. `true` renders the whole window;
   * pass `{ region, cursor }` like {@link PixelsOptions} to keep only a rectangle, which is much cheaper. If the terminal
   * shrinks, the region is clipped to the frame (to 0x0 when nothing is left). Default: off.
   */
  pixels?: boolean | PixelsOptions;
  // fixme: placeholder copy
  /** Stop capturing and reject when the action shows more frames than this. Default: 10000. */
  maxFrames?: number;
}

export interface Frame {
  // fixme: placeholder copy
  /** Milliseconds since `frames()` started capturing. */
  at: number;
  // fixme: placeholder copy
  /** The screen as text, the same as `text()` would have read at that moment. */
  text: string;
  // fixme: placeholder copy
  /** The whole screen state, the same shape as `screen()`. */
  screen: Screen;
  // fixme: placeholder copy
  /** The frame's rendered pixels. Only for captures started with the `pixels` option; they last until the next `frames()` call on this terminal or until it closes. */
  pixels(): Promise<Pixels>;
}

export interface FramesResult<T> {
  // fixme: placeholder copy
  /** What the action returned. */
  result: T;
  // fixme: placeholder copy
  /** Every distinct frame the terminal presented while the action ran, oldest first. The screen as it was before is not included. */
  frames: Frame[];
}

// fixme: placeholder copy
/**
 * An open-file or choose-folder dialog the program opened with `osascript`, `zenity` or `kdialog`, from
 * {@link Terminal.fileDialog}. Answer it with `choose` or `cancel`; until then the program waits like it would on
 * the real dialog.
 */
export interface FileDialog {
  // fixme: placeholder copy
  /** Numbers the dialogs this terminal has opened, from 1. */
  id: number;
  // fixme: placeholder copy
  /** "open" chooses files, "folder" chooses folders. */
  kind: "open" | "folder";
  // fixme: placeholder copy
  /** The command the program ran. */
  tool: "osascript" | "zenity" | "kdialog";
  // fixme: placeholder copy
  /** The file types it asked for as given: uniform type identifiers like "public.font" (osascript), patterns like "*.ttf" (zenity, kdialog) or MIME types (kdialog). Not enforced by `choose`. */
  types: string[];
  // fixme: placeholder copy
  /** Whether it takes more than one path. */
  multiple: boolean;
  // fixme: placeholder copy
  /** Its prompt or title, or null. */
  prompt: string | null;
  // fixme: placeholder copy
  /** The folder it opened in: its default location, or HOME. */
  folder: string;
  // fixme: placeholder copy
  /**
   * Choose one path, or several when `multiple`. Relative paths are resolved from the current directory. Each must
   * exist and be a file (`kind: "open"`) or a folder (`kind: "folder"`). Resolves once the dialog has closed and the
   * program has its answer; in a video or the headed window the dialog first shows the path's folder, highlights it and
   * presses the accept button.
   */
  choose(paths: string | string[]): Promise<void>;
  // fixme: placeholder copy
  /** Press Cancel: the program sees what the real tool does on cancel (osascript's "User canceled." error, exit 1). */
  cancel(): Promise<void>;
}

export interface WaitOptions {
  // fixme: placeholder copy
  /** Milliseconds before giving up. Default: the terminal's timeout. */
  timeout?: number;
  // fixme: placeholder copy
  /** Search the whole history instead of only the visible screen. */
  scrollback?: boolean;
}

export type AgentChoice = "claude" | "codex" | { command: string; args?: string[]; env?: Record<string, string> };

export interface VerifyOptions {
  // fixme: placeholder copy
  /** Which coding agent checks the terminal. Default: claude if it's installed, otherwise codex. Any ACP agent works through `{ command, args }`. */
  agent?: AgentChoice;
  model?: string;
  effort?: string;
  // fixme: placeholder copy
  /** Milliseconds the agent gets. Default: 180000. */
  timeout?: number;
  // fixme: placeholder copy
  /** Save a screenshot, the screen text and the agent's notes when the check fails. Default: true. */
  artifacts?: boolean;
  // fixme: placeholder copy
  /** Let the agent type, press keys and click while checking. Default: false (it only looks). */
  interact?: boolean;
  // fixme: placeholder copy
  /** Return the result instead of throwing when the check fails. */
  soft?: boolean;
}

export interface VerifyResult {
  pass: boolean;
  reason: string;
  agent: string;
  durationMs: number;
  artifacts: string[];
  // fixme: placeholder copy
  /** Set when the agent could not run or never reported a result; `pass` is false and `reason` says why. */
  error?: string;
}
