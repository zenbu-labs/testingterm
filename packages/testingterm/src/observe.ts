import type { Connection, Reply } from "./engine.ts";
import type { Terminal } from "./terminal.ts";

// A read's reply, with the engine's state version at the time of the read. A closed terminal's cached state has none.
export type Read = Reply & { version?: number };

// Terminal fills this in so assertions and locators can read with versions without it being public API.
export const internals: { read?: (terminal: Terminal, op: string, params: Record<string, unknown>) => Promise<Read> } = {};

export function read(terminal: Terminal, op: string, params: Record<string, unknown> = {}): Promise<Read> {
  return internals.read!(terminal, op, params);
}

// Reads until `pass` accepts a reply or `timeout` runs out. The engine holds each read after the first until something a test can read has changed, so `pass` runs once per change, never on a timer. Once the program has exited and its output is read, the screen can't change, so only a resume record is waited for.
export async function until(terminal: Terminal, op: string, params: Record<string, unknown>, pass: (reply: Read) => boolean, timeout: number): Promise<{ passed: boolean; reply: Read }> {
  const deadline = performance.now() + timeout;
  let reply = await read(terminal, op, params);
  for (;;) {
    if (pass(reply)) return { passed: true, reply };
    const left = Math.ceil(deadline - performance.now());
    if (left <= 0 || reply.version === undefined || (reply.exited === true && op !== "resume")) return { passed: false, reply };
    const next = await read(terminal, op, { ...params, after: reply.version, timeout: left });
    // At the timeout the engine answers with only the version when nothing changed.
    if (next.version === reply.version) return { passed: false, reply: { ...reply, exited: next.exited } };
    reply = next;
  }
}

let watches = 0;

// Waits until `regex` matches the screen, or the history with `scrollback`. The engine hands over every screen it shows and also ends the wait, at the timeout or when the program exits.
export async function waitForMatch(connection: Connection, regex: RegExp, options: { timeout: number; scrollback: boolean }): Promise<{ match: string; elapsedMs: number }> {
  const started = performance.now();
  const own = new RegExp(regex);
  const watch = { watch: ++watches, shown: String(regex) };
  for (;;) {
    const { texts } = await connection.request<Reply & { texts: string[] }>("wait", { ...watch, ...options });
    for (const text of texts) {
      own.lastIndex = 0;
      const match = own.exec(text)?.[0];
      if (match === undefined) continue;
      // It matched, whatever becomes of the terminal now.
      connection.request("wait", { ...watch, end: true }).catch(() => {});
      return { match, elapsedMs: Math.round(performance.now() - started) };
    }
  }
}

// Whether a failed wait ended because the program had exited: engine wait failures and locator failures carry `exited`.
export function endedByExit(error: unknown): boolean {
  return (error as { exited?: boolean }).exited === true;
}

// A wait that ran out, or ended with the program, carries the screen it ended on. Any other error (the engine is gone, say) says nothing about the screen.
export function missed(error: unknown): boolean {
  return (error as { screen?: string }).screen !== undefined;
}

// What the terminal did with a program's last OSC report (resume or status), for messages that say why nothing matched.
export function lastReport(last: { verdict: string; reason?: string } | null | undefined): string {
  // fixme: placeholder copy
  return last ? `the last report was ${last.verdict}${last.reason ? `: ${last.reason}` : ""}` : "the program sent no reports";
}

// Waits stop early once the program has exited, so failure messages say which it was.
export function waitedFor(timeout: number, exited: boolean): string {
  // fixme: placeholder copy
  return exited ? "before the program exited" : `within ${timeout}ms`;
}
