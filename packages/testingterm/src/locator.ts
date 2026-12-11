import { setTimeout as sleep } from "node:timers/promises";

import { shareInstanceof } from "./context.ts";
import type { Terminal } from "./terminal.ts";
import type { Box, ClickOptions } from "./types.ts";

export type TextQuery = string | RegExp;

const POLL_MS = 30;

export class LocatorError extends Error {
  readonly screen: string | undefined;
  constructor(message: string, screen?: string) {
    super(message);
    this.name = "LocatorError";
    this.screen = screen;
  }
}

export class Locator {
  readonly terminal: Terminal;
  readonly query: TextQuery;
  private readonly exact: boolean;
  private readonly index: number | null;

  constructor(terminal: Terminal, query: TextQuery, exact: boolean, index: number | null) {
    this.terminal = terminal;
    this.query = query;
    this.exact = exact;
    this.index = index;
  }

  toString(): string {
    const nth = this.index === null ? "" : this.index === -1 ? ".last()" : `.nth(${this.index})`;
    return `getByText(${this.query instanceof RegExp ? String(this.query) : JSON.stringify(this.query)})${nth}`;
  }

  // fixme: placeholder copy
  /** The first match. */
  first(): Locator {
    return new Locator(this.terminal, this.query, this.exact, 0);
  }

  // fixme: placeholder copy
  /** The last match. */
  last(): Locator {
    return new Locator(this.terminal, this.query, this.exact, -1);
  }

  // fixme: placeholder copy
  /** The match at `index`, counting from 0 in reading order. */
  nth(index: number): Locator {
    return new Locator(this.terminal, this.query, this.exact, index);
  }

  // fixme: placeholder copy
  /** Every current match, without waiting. */
  async all(): Promise<Box[]> {
    let boxes = await this.terminal.find(this.query);
    if (this.exact && typeof this.query === "string") {
      const lines = (await this.terminal.screen()).lines;
      boxes = boxes.filter((box) => {
        const line = lines[box.row] ?? "";
        const chars = [...line];
        const before = chars[box.col - 1];
        const after = chars[box.col + [...box.text].length];
        return (before === undefined || /\s/.test(before)) && (after === undefined || /\s/.test(after));
      });
    }
    return boxes;
  }

  // fixme: placeholder copy
  /** How many places match right now. */
  async count(): Promise<number> {
    return (await this.all()).length;
  }

  // fixme: placeholder copy
  /** Whether it matches right now, without waiting. */
  async isVisible(): Promise<boolean> {
    return (await this.count()) > 0;
  }

  private pick(boxes: Box[]): Box | "ambiguous" | null {
    if (boxes.length === 0) return null;
    if (this.index === null) return boxes.length === 1 ? boxes[0] : "ambiguous";
    return (this.index === -1 ? boxes.at(-1) : boxes[this.index]) ?? null;
  }

  // fixme: placeholder copy
  /** Wait for the text, then return where it is on screen. Errors if several places match and no index was chosen. */
  async box(options: { timeout?: number } = {}): Promise<Box> {
    const timeout = options.timeout ?? this.terminal.timeout;
    const deadline = Date.now() + timeout;
    try {
      await this.terminal.waitForText(this.query, { timeout });
    } catch (error) {
      const screen = (error as { screen?: string }).screen;
      // fixme: placeholder copy
      throw new LocatorError(`${this} did not appear within ${timeout}ms`, screen);
    }
    for (;;) {
      const boxes = await this.all();
      const picked = this.pick(boxes);
      if (picked === "ambiguous") {
        const places = boxes.map((b) => `  row ${b.row}, col ${b.col}: ${JSON.stringify(b.text)}`).join("\n");
        // fixme: placeholder copy
        throw new LocatorError(`${this} matched ${boxes.length} places; use .first(), .last() or .nth(i) to pick one:\n${places}`);
      }
      if (picked) return picked;
      if (Date.now() >= deadline) {
        // fixme: placeholder copy
        throw new LocatorError(`${this} did not appear within ${timeout}ms`, await this.terminal.text().catch(() => undefined));
      }
      await sleep(POLL_MS);
    }
  }

  // fixme: placeholder copy
  /** Wait until the text is visible (default) or hidden. */
  async waitFor(options: { state?: "visible" | "hidden"; timeout?: number } = {}): Promise<void> {
    if (options.state !== "hidden") {
      await this.box(options);
      return;
    }
    const timeout = options.timeout ?? this.terminal.timeout;
    if (typeof this.query === "string" && !this.exact && this.index === null) {
      await this.terminal.waitForGone(this.query, { timeout });
      return;
    }
    const deadline = Date.now() + timeout;
    while ((await this.count()) > 0) {
      // fixme: placeholder copy
      if (Date.now() >= deadline) throw new LocatorError(`${this} was still visible after ${timeout}ms`, await this.terminal.text());
      await sleep(POLL_MS);
    }
  }

  // fixme: placeholder copy
  /** Wait for the text and click its center. */
  async click(options: ClickOptions & { timeout?: number } = {}): Promise<Box> {
    const box = await this.box(options);
    await this.terminal.click(box.center, options);
    return box;
  }

  // fixme: placeholder copy
  /** Wait for the text and double click it. */
  async dblclick(options: Omit<ClickOptions, "count"> & { timeout?: number } = {}): Promise<Box> {
    return this.click({ ...options, count: 2 });
  }

  // fixme: placeholder copy
  /** Wait for the text and move the mouse over it. */
  async hover(options: { timeout?: number } = {}): Promise<Box> {
    const box = await this.box(options);
    await this.terminal.move(box.center);
    return box;
  }
}

shareInstanceof(Locator, "Locator");
