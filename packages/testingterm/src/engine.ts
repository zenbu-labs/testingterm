import { spawn, type ChildProcess } from "node:child_process";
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
  fps: number;
  overlay: boolean;
  profile?: string;
  keepAlive: boolean;
  cursor: boolean;
  title?: string;
  visible?: boolean;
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
    this.closed = error;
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

const live = new Set<ChildProcess>();
process.once("exit", () => {
  for (const child of live) child.stdin?.end();
});

export interface Engine {
  connection: Connection;
  process: ChildProcess;
}

export function startEngine(config: EngineConfig): Engine {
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
    stderr = (stderr + chunk).slice(-4000);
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
  child.on("exit", (code) => {
    live.delete(child);
    // fixme: placeholder copy
    const detail = stderr.trim().split("\n").at(-1);
    connection.fail(new EngineError(detail && code ? `the terminal stopped: ${detail}` : "the terminal is closed"));
  });
  return { connection, process: child };
}

export function connectSocket(socketPath: string): Promise<Connection> {
  return new Promise((resolve, reject) => {
    const socket = net.connect(socketPath);
    const connection = new Connection(
      (line) => socket.write(line),
      () => socket.end(),
    );
    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => connection.data(chunk));
    socket.once("connect", () => resolve(connection));
    socket.once("error", (error) => {
      reject(error);
      connection.fail(error);
    });
    socket.on("close", () => connection.fail(new EngineError("the terminal is closed")));
  });
}
