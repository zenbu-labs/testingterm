import { spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import net from "node:net";

import { EngineError } from "./errors.ts";
import { engineBinary } from "./paths.ts";

export { EngineError };

export interface EngineConfig {
  command: string[];
  cwd?: string;
  env?: Record<string, string>;
  cols: number;
  rows: number;
  fontSize: number;
  scale: number;
  padding: number;
  theme: unknown;
  headed: boolean;
  stdio: boolean;
  listen?: string;
  record?: string;
  holdVideo?: boolean;
  fps: number;
  overlay: boolean;
  titleBar?: boolean;
  profile?: string;
  keepAlive: boolean;
  cursor: boolean;
  title?: string;
  visible?: boolean;
  outputDelay?: number;
  capabilities?: unknown;
}


export type Reply = Record<string, unknown> & { ok?: boolean; error?: string; screen?: string };

interface Pending {
  resolve(reply: Reply): void;
  reject(error: Error): void;
}

export interface ExitEvent {
  exitCode: number | null;
  signal: string | null;
}

export class Connection {
  private next = 1;
  private readonly pending = new Map<number, Pending>();
  private partial: string[] = [];
  private closed: Error | null = null;
  exit: ExitEvent | null = null;
  onExit: ((event: ExitEvent) => void) | null = null;
  onBusy: ((busy: boolean) => void) | null = null;

  private readonly write: (line: string) => void;
  private readonly end: () => void;

  constructor(write: (line: string) => void, end: () => void) {
    this.write = write;
    this.end = end;
  }

  data(chunk: string) {
    let start = 0;
    let newline = chunk.indexOf("\n");
    if (newline === -1) {
      this.partial.push(chunk);
      return;
    }
    for (; newline !== -1; start = newline + 1, newline = chunk.indexOf("\n", start)) {
      this.partial.push(chunk.slice(start, newline));
      const line = this.partial.join("");
      this.partial = [];
      if (!line) continue;
      let message: Reply;
      try {
        message = JSON.parse(line) as Reply;
      } catch {
        continue;
      }
      if (message.event === "exit") {
        this.exit = { exitCode: (message.exitCode as number | null) ?? null, signal: (message.signal as string | null) ?? null };
        this.onExit?.(this.exit);
        continue;
      }
      const id = message.id as number;
      const waiter = this.pending.get(id);
      if (!waiter) continue;
      this.pending.delete(id);
      if (this.pending.size === 0) this.onBusy?.(false);
      if (message.ok === false) waiter.reject(Object.assign(new EngineError(String(message.error), message.screen), message.exited === true ? { exited: true } : {}));
      else waiter.resolve(message);
    }
    if (start < chunk.length) this.partial.push(chunk.slice(start));
  }

  fail(error: Error) {
    if (this.closed) return;
    this.closed = error;
    if (this.pending.size) this.onBusy?.(false);
    for (const waiter of this.pending.values()) waiter.reject(error);
    this.pending.clear();
  }

  request<T extends Reply = Reply>(op: string, params: Record<string, unknown> = {}): Promise<T> {
    if (this.closed) return Promise.reject(this.closed);
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      if (this.pending.size === 0) this.onBusy?.(true);
      this.pending.set(id, { resolve: resolve as (reply: Reply) => void, reject });
      this.write(`${JSON.stringify({ id, op, ...params })}\n`);
    });
  }

  close() {
    this.end();
  }
}

// Enough of the end of stderr to hold a panic's message above its backtrace.
const STDERR_KEPT = 64 * 1024;

const live = new Set<ChildProcess>();
let ending = false;
process.once("exit", () => {
  for (const child of live) child.stdin?.end();
});

// Closes every engine this process started and waits until they have written their videos and profiles, as when
// their terminals close. No engine starts after this.
export async function endEngines(timeoutMs = 10_000): Promise<void> {
  ending = true;
  const exits = [...live].map((child) => {
    child.ref();
    const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
    child.stdin?.end();
    return exited;
  });
  let timer: NodeJS.Timeout | undefined;
  await Promise.race([Promise.all(exits), new Promise<void>((resolve) => (timer = setTimeout(resolve, timeoutMs)))]);
  clearTimeout(timer);
}

export interface Engine {
  connection: Connection;
  process: ChildProcess;
}

export function startEngine(config: EngineConfig): Engine {
  // fixme: placeholder copy
  if (ending) throw new EngineError("testingterm is shutting down");
  const child = spawn(engineBinary(config.headed), ["--config", JSON.stringify(config)], {
    stdio: ["pipe", "pipe", "pipe"],
    env: process.env,
  });
  let stderr = "";
  const connection = new Connection(
    (line) => child.stdin!.write(line),
    () => child.stdin!.end(),
  );
  child.stdout!.setEncoding("utf8");
  child.stdout!.on("data", (chunk: string) => connection.data(chunk));
  child.stderr!.setEncoding("utf8");
  const debug = Boolean(process.env.TESTINGTERM_DEBUG);
  child.stderr!.on("data", (chunk: string) => {
    if (debug) process.stderr.write(chunk);
    stderr += chunk;
    if (stderr.length > 2 * STDERR_KEPT) stderr = stderr.slice(-STDERR_KEPT);
  });
  child.stdin!.on("error", () => {});
  const handles = [child.stdout as unknown as { ref(): void; unref(): void }, child.stderr as unknown as { ref(): void; unref(): void }, child.stdin as unknown as { ref?(): void; unref?(): void }];
  const idle = () => {
    for (const handle of handles) handle.unref?.();
    child.unref();
  };
  connection.onBusy = (busy) => {
    if (!busy) return idle();
    for (const handle of handles) handle.ref?.();
    child.ref();
  };
  idle();
  live.add(child);
  child.on("error", (error) => connection.fail(error));
  // "close" comes once stdout and stderr are read to the end, so the reason the engine wrote is never lost; it is not
  // waited for long, since a process that inherited the pipes and outlives the engine would hold it back.
  const closed = (code: number | null) => connection.fail(closedError(code === 0 ? "" : stderr, code !== null));
  child.on("exit", (code) => {
    live.delete(child);
    setTimeout(() => closed(code), 5000).unref();
  });
  child.on("close", closed);
  return { connection, process: child };
}

const PANIC = /^thread '[^']*'(?: \(\d+\))? panicked at /;

// Why the engine exited: its last "testingterm-engine: ..." error, or the message under a panic's header. Other lines
// (TESTINGTERM_DEBUG timings, warnings from system frameworks, backtraces) never count as the reason.
function engineReason(stderr: string): string | undefined {
  const lines = stderr.split("\n").map((line) => line.trim());
  for (let i = lines.length - 1; i >= 0; i--) {
    if (lines[i].startsWith("testingterm-engine: ")) return lines[i];
    if (!PANIC.test(lines[i])) continue;
    for (const line of lines.slice(i + 1)) {
      if (line === "stack backtrace:" || line.startsWith("note: ")) break;
      if (line) return line;
    }
    return lines[i];
  }
  return undefined;
}

// When the engine is known to have failed (an error exit code), its last line is the reason even without the usual
// prefix, like a loader error. Otherwise only its own errors count, since it may have exited for another reason.
export function engineFailure(stderr: string, failed: boolean): string | undefined {
  const reason = engineReason(stderr);
  if (reason || !failed) return reason;
  return stderr.split("\n").map((line) => line.trim()).filter((line) => line && !line.startsWith("note: ") && !/^\[\w+\] /.test(line)).at(-1);
}

function closedError(stderr: string, failed = false): EngineError {
  const reason = engineFailure(stderr, failed);
  // fixme: placeholder copy
  return new EngineError(reason ? `the terminal stopped: ${reason}` : "the terminal is closed");
}

export function readEngineLog(log: string | undefined): string {
  if (!log) return "";
  let fd: number | undefined;
  try {
    fd = fs.openSync(log, "r");
    const size = fs.fstatSync(fd).size;
    const tail = Buffer.alloc(Math.min(size, STDERR_KEPT));
    fs.readSync(fd, tail, 0, tail.length, size - tail.length);
    return tail.toString("utf8");
  } catch {
    return "";
  } finally {
    if (fd !== undefined) fs.closeSync(fd);
  }
}

// `log` is the file the engine's stderr goes to, read only when the engine closes the connection.
const CLOSE_TIMEOUT_MS = 1000;

export function connectSocket(socketPath: string, log?: string): Promise<Connection> {
  return new Promise((resolve, reject) => {
    const socket = net.connect(socketPath);
    let ended = false;
    const connection = new Connection(
      (line) => socket.write(line),
      () => {
        ended = true;
        socket.end();
        // An open socket keeps the process running, and the end can go unanswered.
        setTimeout(() => socket.destroy(), CLOSE_TIMEOUT_MS).unref();
      },
    );
    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => connection.data(chunk));
    let connected = false;
    socket.once("connect", () => {
      connected = true;
      resolve(connection);
    });
    // Once connected, an error (a reset when the engine exits) is always followed by "close", which says why.
    socket.on("error", (error) => {
      if (connected) return;
      reject(error);
      connection.fail(error);
    });
    socket.on("close", () => connection.fail(closedError(ended ? "" : readEngineLog(log))));
  });
}
