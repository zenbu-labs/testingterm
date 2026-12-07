import { AsyncLocalStorage } from "node:async_hooks";
import os from "node:os";
import path from "node:path";

import type { VideoMode } from "./types.ts";

export interface Step {
  at: number;
  action: string;
  terminal: string;
}

export interface Scope {
  name: string;
  file: string | null;
  artifacts: string;
  terminals: Set<{ close(): Promise<unknown>; failureArtifacts(): Promise<string[]> }>;
  // Isolated HOMEs of closed terminals kept for resume(); removed when the scope ends.
  homes: Set<string>;
  produced: string[];
  steps: Step[];
  started: number;
}

function stamp(): string {
  return new Date().toISOString().replace(/[:.]/g, "-").replace("T", "_").slice(0, 19);
}

export const settings = {
  artifacts: process.env.TESTINGTERM_ARTIFACTS ?? path.join(os.tmpdir(), "testingterm", `run-${stamp()}-${process.pid}`),
  headed: process.env.TESTINGTERM_HEADED === "1",
  slowMo: Number(process.env.TESTINGTERM_SLOW_MO ?? 0),
  video: (process.env.TESTINGTERM_VIDEO ?? "off") as VideoMode,
  profile: process.env.TESTINGTERM_PROFILE === "1",
  timeout: Number(process.env.TESTINGTERM_TIMEOUT ?? 5000),
  theme: process.env.TESTINGTERM_THEME as string | undefined,
  capabilities: process.env.TESTINGTERM_CAPABILITIES as string | undefined,
};

export const rootScope: Scope = {
  name: "script",
  file: null,
  artifacts: settings.artifacts,
  terminals: new Set(),
  homes: new Set(),
  produced: [],
  steps: [],
  started: Date.now(),
};

export const scopes = new AsyncLocalStorage<Scope>();

export function currentScope(): Scope {
  return scopes.getStore() ?? rootScope;
}

export function safeName(name: string): string {
  return name.replace(/[^a-zA-Z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 60) || "terminal";
}
