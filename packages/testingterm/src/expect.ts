import { isDeepStrictEqual, inspect } from "node:util";

import { Locator, untilMatches, type TextQuery } from "./locator.ts";
import { endedByExit, lastReport, missed, until, waitedFor, type Read } from "./observe.ts";
import { Terminal } from "./terminal.ts";
import type { Point, ResumeRecord, ResumeReport, Screen, StatusRecord, StatusReport } from "./types.ts";

export class AssertionError extends Error {
  readonly screen: string | undefined;
  constructor(message: string, screen?: string) {
    super(message);
    this.name = "AssertionError";
    this.screen = screen;
  }
}

function show(query: TextQuery): string {
  return query instanceof RegExp ? String(query) : JSON.stringify(query);
}

function excerpt(screen: string): string {
  const lines = screen.replace(/\n{3,}/g, "\n\n").split("\n");
  return lines.length > 40 ? [...lines.slice(0, 40), `… ${lines.length - 40} more lines`].join("\n") : screen;
}

function failWith(message: string, screen?: string): never {
  throw new AssertionError(screen === undefined ? message : `${message}\n\nscreen:\n${excerpt(screen)}`, screen);
}

function matches(text: string, query: TextQuery): boolean {
  if (!(query instanceof RegExp)) return text.includes(query);
  // A g or y regex keeps lastIndex between calls; every check must test the text from the start.
  query.lastIndex = 0;
  return query.test(text);
}

export interface TerminalAssertions {
  readonly not: TerminalAssertions;
  // fixme: placeholder copy
  /** Waits until the screen contains the text (or matches the regex). */
  toHaveText(text: TextQuery, options?: { timeout?: number; scrollback?: boolean }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the whole visible screen equals `text`, ignoring trailing whitespace. */
  toHaveScreen(text: string, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the title contains `title`. */
  toHaveTitle(title: TextQuery, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the program has copied exactly `text` with OSC 52, or something matching the regex. */
  toHaveClipboard(text: TextQuery, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /**
   * Waits until the program has an OSC 7577 resume record, with this `argv` and `cwd` when given. `.not` without
   * arguments waits until there is no record; with `argv` or `cwd` it waits until the record is not that one.
   */
  toHaveResumeRecord(expected?: { argv?: string[]; cwd?: string | null }, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /**
   * Waits until the program has an OSC 7501 status record with these fields, like `{ state: "blocked", kind: "permission" }`.
   * Fields left out match anything, except `id`: left out, it means the root record (`id: null`). `.not` waits until
   * no record matches.
   */
  toHaveStatus(expected?: Partial<StatusRecord>, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the pixel at `point` (screenshot pixels, or the center of a `{ col, row }` cell) is `color` ("#rrggbb"), each channel within `tolerance` (default 0). */
  toHaveColorAt(point: Point, color: string, options?: { tolerance?: number; timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the cursor is at the cell. */
  toHaveCursorAt(cell: { col: number; row: number }, options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits for the program to exit, with `code` if given. */
  toHaveExited(options?: { code?: number; timeout?: number }): Promise<void>;
}

export interface LocatorAssertions {
  readonly not: LocatorAssertions;
  // fixme: placeholder copy
  /** Waits until the locator matches somewhere on screen. */
  toBeVisible(options?: { timeout?: number }): Promise<void>;
  // fixme: placeholder copy
  /** Waits until the locator matches exactly `count` places. */
  toHaveCount(count: number, options?: { timeout?: number }): Promise<void>;
}

export interface ValueAssertions<T> {
  readonly not: ValueAssertions<T>;
  toBe(expected: T): void;
  toEqual(expected: unknown): void;
  toBeTruthy(): void;
  toContain(expected: unknown): void;
  toMatch(pattern: RegExp | string): void;
  toBeGreaterThan(value: number): void;
  toBeLessThan(value: number): void;
}

function terminalAssertions(terminal: Terminal, negated: boolean): TerminalAssertions {
  const fail: (message: string, screen?: string) => never = (message, screen) => {
    try {
      failWith(message, screen);
    } catch (error) {
      (error as { terminal?: Terminal }).terminal = terminal;
      throw error;
    }
  };
  const timeoutOf = (options?: { timeout?: number }) => options?.timeout ?? terminal.timeout;
  return {
    get not() {
      return terminalAssertions(terminal, !negated);
    },
    async toHaveText(text, options) {
      const timeout = timeoutOf(options);
      if (!negated) {
        try {
          await terminal.waitForText(text, { timeout, scrollback: options?.scrollback });
        } catch (error) {
          if (!missed(error)) throw error;
          // fixme: placeholder copy
          fail(`expected the terminal to show ${show(text)} ${waitedFor(timeout, endedByExit(error))}`, (error as { screen?: string }).screen ?? (await terminal.text()));
        }
        return;
      }
      const { passed, reply } = await until(terminal, options?.scrollback ? "scrollback" : "screen", {}, (r) => !matches(r.text as string, text), timeout);
      // fixme: placeholder copy
      if (!passed) fail(`expected the terminal not to show ${show(text)} ${waitedFor(timeout, reply.exited === true)}`, reply.text as string);
    },
    async toHaveScreen(expected, options) {
      const timeout = timeoutOf(options);
      const normalize = (s: string) => s.split("\n").map((l) => l.trimEnd()).join("\n").trimEnd();
      const want = normalize(expected);
      const { passed, reply } = await until(terminal, "screen", {}, (r) => (normalize(r.text as string) === want) !== negated, timeout);
      // fixme: placeholder copy
      if (!passed) fail(`expected the screen ${negated ? "not " : ""}to equal:\n${expected}`, reply.text as string);
    },
    async toHaveTitle(title, options) {
      const timeout = timeoutOf(options);
      const { passed, reply } = await until(terminal, "screen", {}, (r) => matches(r.title as string, title) !== negated, timeout);
      // fixme: placeholder copy
      if (!passed) fail(`expected the title ${negated ? "not " : ""}to match ${show(title)}, but it is ${JSON.stringify(reply.title)}`);
    },
    async toHaveClipboard(text, options) {
      const timeout = timeoutOf(options);
      const hit = (copied: string | null) => copied !== null && (text instanceof RegExp ? matches(copied, text) : copied === text);
      const { passed, reply } = await until(terminal, "clipboard", {}, (r) => hit(r.text as string | null) !== negated, timeout);
      const last = reply.text as string | null;
      // fixme: placeholder copy
      if (!passed) fail(`expected the clipboard ${negated ? "not " : ""}to be ${show(text)}, but it is ${last === null ? "empty (nothing copied)" : JSON.stringify(last)}`);
    },
    async toHaveColorAt(point, color, options) {
      const timeout = timeoutOf(options);
      const tolerance = options?.tolerance ?? 0;
      const match = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color);
      // fixme: placeholder copy
      if (!match) throw new TypeError(`toHaveColorAt needs a color like "#1ec81e", got ${JSON.stringify(color)}`);
      const want = match.slice(1).map((hex) => parseInt(hex, 16));
      let x: number;
      let y: number;
      if ("col" in point) {
        const { cellWidth, cellHeight, padding, titleBarHeight } = (await terminal.info()) as unknown as { cellWidth: number; cellHeight: number; padding: number; titleBarHeight: number };
        x = Math.floor(padding + (point.col + 0.5) * cellWidth);
        y = Math.floor(titleBarHeight + padding + (point.row + 0.5) * cellHeight);
      } else {
        x = Math.floor(point.x);
        y = Math.floor(point.y);
      }
      const rgb = (r: Read) => [...Buffer.from(r.rgba as string, "base64").subarray(0, 3)];
      const { passed, reply } = await until(terminal, "pixels", { region: { x, y, w: 1, h: 1 } }, (r) => rgb(r).every((value, i) => Math.abs(value - want[i]!) <= tolerance) !== negated, timeout);
      const seen = rgb(reply);
      const hex = "#" + seen.map((value) => value.toString(16).padStart(2, "0")).join("");
      const within = tolerance ? ` (±${tolerance} per channel)` : "";
      // fixme: placeholder copy
      if (!passed) fail(`expected the pixel at ${x},${y} ${negated ? "not " : ""}to be ${color.toLowerCase()}${within} ${waitedFor(timeout, reply.exited === true)}, but it is ${hex}`);
    },
    async toHaveResumeRecord(expected, options) {
      const timeout = timeoutOf(options);
      const fits = (record: ResumeRecord | null) =>
        record !== null && (expected?.argv === undefined || isDeepStrictEqual(record.argv, expected.argv)) && (expected?.cwd === undefined || record.cwd === expected.cwd);
      const { passed, reply } = await until(terminal, "resume", {}, (r) => fits(r.record as ResumeRecord | null) !== negated, timeout);
      if (passed) return;
      const last = reply.record as ResumeRecord | null;
      const wanted = expected?.argv !== undefined || expected?.cwd !== undefined ? ` ${inspect(expected)}` : "";
      // fixme: placeholder copy
      fail(`expected ${negated ? "no " : "a "}resume record${wanted} within ${timeout}ms, but the record is ${last === null ? "empty" : inspect(last)}; ${lastReport((reply.reports as ResumeReport[]).at(-1))}`);
    },
    async toHaveStatus(expected = {}, options) {
      const timeout = timeoutOf(options);
      const wanted: Partial<StatusRecord> = { ...expected, id: expected.id ?? null };
      const fits = (record: StatusRecord) => Object.entries(wanted).every(([key, value]) => value === undefined || record[key as keyof StatusRecord] === value);
      const { passed, reply } = await until(terminal, "status", {}, (r) => (r.records as StatusRecord[]).some(fits) !== negated, timeout);
      if (passed) return;
      const records = reply.records as StatusRecord[];
      // fixme: placeholder copy
      fail(`expected ${negated ? "no " : "a "}status record matching ${inspect(wanted, { breakLength: Infinity })} ${waitedFor(timeout, reply.exited === true)}, but the records are ${records.length ? inspect(records, { breakLength: Infinity }) : "empty"}; ${lastReport(reply.last as StatusReport | null)}`);
    },
    async toHaveCursorAt(cell, options) {
      const timeout = timeoutOf(options);
      const at = (r: Read) => r.cursor as Screen["cursor"];
      const { passed, reply } = await until(terminal, "screen", {}, (r) => (at(r)?.col === cell.col && at(r)?.row === cell.row) !== negated, timeout);
      const last = at(reply);
      // fixme: placeholder copy
      if (!passed) fail(`expected the cursor ${negated ? "not " : ""}at col ${cell.col}, row ${cell.row}, but it is at ${last ? `col ${last.col}, row ${last.row}` : "no cell"}`, reply.text as string);
    },
    async toHaveExited(options) {
      const timeout = timeoutOf(options);
      if (negated) {
        const screen = await terminal.screen();
        // fixme: placeholder copy
        if (screen.exited) fail(`expected the program to still be running, but it exited with code ${screen.exitCode}`, screen.text);
        return;
      }
      let status;
      try {
        status = await terminal.waitForExit({ timeout });
      } catch (error) {
        // fixme: placeholder copy
        fail(`expected the program to exit within ${timeout}ms`, (error as { screen?: string }).screen);
      }
      if (options?.code !== undefined && status.exitCode !== options.code) {
        // fixme: placeholder copy
        fail(`expected exit code ${options.code}, got ${status.exitCode}${status.signal ? ` (${status.signal})` : ""}`, await terminal.scrollback());
      }
    },
  };
}

function locatorAssertions(locator: Locator, negated: boolean): LocatorAssertions {
  const fail: (message: string, screen?: string) => never = (message, screen) => {
    try {
      failWith(message, screen);
    } catch (error) {
      (error as { terminal?: Terminal }).terminal = locator.terminal;
      throw error;
    }
  };
  const timeoutOf = (options?: { timeout?: number }) => options?.timeout ?? locator.terminal.timeout;
  return {
    get not() {
      return locatorAssertions(locator, !negated);
    },
    async toBeVisible(options) {
      const timeout = timeoutOf(options);
      try {
        await locator.waitFor({ state: negated ? "hidden" : "visible", timeout });
      } catch (error) {
        if (!missed(error)) throw error;
        // fixme: placeholder copy
        fail(`expected ${locator} ${negated ? "not " : ""}to be visible ${waitedFor(timeout, endedByExit(error))}`, (error as { screen?: string }).screen ?? (await locator.terminal.text()));
      }
    },
    async toHaveCount(count, options) {
      const timeout = timeoutOf(options);
      const { passed, boxes, exited } = await untilMatches(locator, (boxes) => (boxes.length === count) !== negated, timeout);
      // fixme: placeholder copy
      if (!passed) fail(`expected ${locator} ${negated ? "not " : ""}to match ${count} places ${waitedFor(timeout, exited)}, found ${boxes.length}`, await locator.terminal.text());
    },
  };
}

function valueAssertions<T>(value: T, negated: boolean): ValueAssertions<T> {
  const check = (ok: boolean, message: string) => {
    if (ok === negated) failWith(negated ? message.replace("expected", "expected not") : message);
  };
  const show = (v: unknown) => inspect(v, { depth: 4, breakLength: 100 });
  return {
    get not() {
      return valueAssertions(value, !negated);
    },
    toBe: (expected) => check(Object.is(value, expected), `expected ${show(value)} to be ${show(expected)}`),
    toEqual: (expected) => check(isDeepStrictEqual(value, expected), `expected ${show(value)} to equal ${show(expected)}`),
    toBeTruthy: () => check(Boolean(value), `expected ${show(value)} to be truthy`),
    toContain: (expected) =>
      check(
        typeof value === "string" ? value.includes(String(expected)) : Array.isArray(value) ? value.includes(expected) : false,
        `expected ${show(value)} to contain ${show(expected)}`,
      ),
    toMatch: (pattern) => check(typeof value === "string" && (pattern instanceof RegExp ? pattern.test(value) : value.includes(pattern)), `expected ${show(value)} to match ${show(pattern)}`),
    toBeGreaterThan: (n) => check(typeof value === "number" && value > n, `expected ${show(value)} to be greater than ${n}`),
    toBeLessThan: (n) => check(typeof value === "number" && value < n, `expected ${show(value)} to be less than ${n}`),
  };
}

// fixme: placeholder copy
/**
 * Assertions that retry until they pass or time out, so tests don't need sleeps.
 * `expect(terminal)` and `expect(locator)` wait; `expect(value)` checks once.
 */
export function expect(target: Terminal): TerminalAssertions;
export function expect(target: Locator): LocatorAssertions;
export function expect<T>(target: T): ValueAssertions<T>;
export function expect(target: unknown): TerminalAssertions | LocatorAssertions | ValueAssertions<unknown> {
  if (target instanceof Terminal) return terminalAssertions(target, false);
  if (target instanceof Locator) return locatorAssertions(target, false);
  return valueAssertions(target, false);
}
