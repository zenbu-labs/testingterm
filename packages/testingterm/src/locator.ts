import { shareInstanceof } from "./context.ts";
import { boxes, findParams } from "./find.ts";
import { read, until, waitedFor } from "./observe.ts";
import type { Terminal } from "./terminal.ts";
import type { Box, ClickOptions } from "./types.ts";

export type TextQuery = string | RegExp;

export class LocatorError extends Error {
  readonly screen: string | undefined;
  constructor(message: string, screen?: string) {
    super(message);
    this.name = "LocatorError";
    this.screen = screen;
  }
}

// A locator's matches; a module function so it stays out of the public API.
export let untilMatches: (locator: Locator, pass: (boxes: Box[]) => boolean, timeout: number) => Promise<{ passed: boolean; boxes: Box[]; exited: boolean }>;

export class Locator {
  readonly terminal: Terminal;
  readonly query: TextQuery;
  private readonly exact: boolean;
  private readonly index: number | null;

  static {
    untilMatches = async (locator, pass, timeout) => {
      const { passed, reply } = await until(locator.terminal, "find", findParams(locator.query, locator.exact), (r) => pass(boxes(r, locator.query)), timeout);
      return { passed, boxes: boxes(reply, locator.query), exited: reply.exited === true };
    };
  }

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
    return boxes(await read(this.terminal, "find", findParams(this.query, this.exact)), this.query);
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
    const { boxes, exited } = await untilMatches(this, (boxes) => this.pick(boxes) !== null, timeout);
    const picked = this.pick(boxes);
    if (picked === "ambiguous") {
      const places = boxes.map((b) => `  row ${b.row}, col ${b.col}: ${JSON.stringify(b.text)}`).join("\n");
      // fixme: placeholder copy
      throw await this.failure(`matched ${boxes.length} places; use .first(), .last() or .nth(i) to pick one:\n${places}`, exited);
    }
    // fixme: placeholder copy
    if (!picked) throw await this.failure(`did not appear ${waitedFor(timeout, exited)}`, exited);
    return picked;
  }

  // A failed wait, tagged like the terminal's own errors so a runner knows which terminal it was and whether the program had exited.
  private async failure(message: string, exited: boolean): Promise<LocatorError> {
    return Object.assign(new LocatorError(`${this} ${message}`, await this.terminal.text().catch(() => undefined)), { terminal: this.terminal, exited });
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
    const { passed, exited } = await untilMatches(this, (boxes) => boxes.length === 0, timeout);
    // fixme: placeholder copy
    if (!passed) throw await this.failure(`did not go away ${waitedFor(timeout, exited)}`, exited);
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
