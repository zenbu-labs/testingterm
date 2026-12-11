import fs from "node:fs";
import path from "node:path";

import { connectSocket, type Connection, type EngineConfig } from "./engine.ts";
import { INSTANCES_DIR, LOGS_DIR, SOCKETS_DIR } from "./paths.ts";

export interface InstanceRecord {
  id: string;
  name: string;
  pid: number;
  // The program's pid when the terminal started; it may belong to another process once the program exits.
  programPid: number | null;
  socket: string;
  command: string[];
  cwd: string;
  cols: number;
  rows: number;
  createdAt: number;
  owner: "cli" | "script";
  ownerPid: number;
  artifacts: string;
  headed: boolean;
  // The engine settings of a terminal started with `testingterm new`, so `testingterm resume` can start it again.
  config?: EngineConfig;
}

export function newId(): string {
  return Math.random().toString(36).slice(2, 6);
}

export function socketPath(id: string): string {
  return path.join(SOCKETS_DIR, `${id}.sock`);
}

export function logPath(id: string): string {
  return path.join(LOGS_DIR, `${id}.log`);
}

// A script's terminal writes its stderr to the script, so only `testingterm new` terminals have a log to read why they stopped.
export function connectInstance(record: InstanceRecord): Promise<Connection> {
  return connectSocket(record.socket, record.owner === "cli" ? logPath(record.id) : undefined);
}

// Instance files can hold the program's --env values, so only their owner may read them.
export function writeInstance(record: InstanceRecord) {
  fs.mkdirSync(INSTANCES_DIR, { recursive: true, mode: 0o700 });
  const file = path.join(INSTANCES_DIR, `${record.id}.json`);
  const temporary = `${file}.${process.pid}.tmp`;
  fs.writeFileSync(temporary, JSON.stringify(record), { mode: 0o600 });
  fs.renameSync(temporary, file);
}

export function removeInstance(id: string) {
  fs.rmSync(path.join(INSTANCES_DIR, `${id}.json`), { force: true });
  fs.rmSync(socketPath(id), { force: true });
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

export function listInstances(): InstanceRecord[] {
  let names: string[];
  try {
    names = fs.readdirSync(INSTANCES_DIR);
  } catch {
    return [];
  }
  const records: InstanceRecord[] = [];
  for (const name of names) {
    if (!name.endsWith(".json")) continue;
    try {
      const record = JSON.parse(fs.readFileSync(path.join(INSTANCES_DIR, name), "utf8")) as InstanceRecord;
      if (alive(record.pid)) records.push(record);
      else removeInstance(record.id);
    } catch {}
  }
  return records.sort((a, b) => a.createdAt - b.createdAt);
}

export function findInstance(selector: string | undefined): InstanceRecord {
  const all = listInstances();
  const chosen = selector ?? process.env.TESTINGTERM_ID;
  if (chosen) {
    const match = all.find((record) => record.id === chosen) ?? all.filter((record) => record.name === chosen).at(-1);
    // fixme: placeholder copy
    if (!match) throw new Error(`no terminal ${chosen}${all.length ? `\n\nrunning:\n${all.map(describe).join("\n")}` : " (none are running; start one with testingterm new)"}`);
    return match;
  }
  // fixme: placeholder copy
  if (all.length === 0) throw new Error("no terminals are running; start one with: testingterm new -- <command>");
  if (all.length === 1) return all[0];
  // fixme: placeholder copy
  throw new Error(`several terminals are running; pass --id <id>\n\nrunning:\n${all.map(describe).join("\n")}`);
}

function age(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.round(s / 60)}m`;
  return `${Math.round(s / 3600)}h`;
}

export function describe(record: InstanceRecord): string {
  const size = `${record.cols}x${record.rows}`;
  return `  ${record.id.padEnd(6)}${record.name.slice(0, 14).padEnd(16)}${String(record.pid).padEnd(8)}${String(record.programPid ?? "-").padEnd(9)}${size.padEnd(9)}${age(Date.now() - record.createdAt).padEnd(6)}${record.owner.padEnd(8)}${record.command.join(" ") || "shell"}`;
}

// fixme: placeholder copy
export const DESCRIBE_HEADER = `  ${"id".padEnd(6)}${"name".padEnd(16)}${"engine".padEnd(8)}${"program".padEnd(9)}${"size".padEnd(9)}${"age".padEnd(6)}${"owner".padEnd(8)}command`;
