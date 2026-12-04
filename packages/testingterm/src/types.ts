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
  /** Font size in points. Default: 13. */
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
}

export interface Cursor {
  col: number;
  row: number;
  visible: boolean;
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
  title: string;
  // fixme: placeholder copy
  /** Whether the program switched to the alternate screen (full screen apps do). */
  altScreen: boolean;
  // fixme: placeholder copy
  /** Whether the program asked for mouse events. Clicks do nothing when it didn't. */
  mouseTracking: boolean;
  bracketedPaste: boolean;
  // fixme: placeholder copy
  /** Kitty keyboard protocol flags the program enabled (0 when off). */
  kittyKeyboard: number;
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

export interface ExitStatus {
  exitCode: number | null;
  signal: string | null;
}

export interface ClickOptions {
  button?: "left" | "right" | "middle";
  // fixme: placeholder copy
  /** Click this many times. Default: 1. */
  count?: number;
  modifiers?: Array<"shift" | "ctrl" | "alt" | "cmd">;
}

// fixme: placeholder copy
/** A point in screenshot pixels, or a cell with `{ col, row }`. */
export type Point = { x: number; y: number } | { col: number; row: number };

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
