import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import { Readable, Writable } from "node:stream";
import { fileURLToPath } from "node:url";

import type { Scope } from "./context.ts";
import { PACKAGE_ROOT } from "./paths.ts";
import type { AgentChoice, VerifyOptions, VerifyResult } from "./types.ts";

const CLAUDE_ACP = "@agentclientprotocol/claude-agent-acp@0.114.0";
const CODEX_ACP = "@zed-industries/codex-acp@latest";

export interface Inspectable {
  id: string;
  name: string;
  command: string[];
  artifacts: string;
  text(): Promise<string>;
  reports(): Promise<unknown[]>;
  screenshot(options: { name: string }): Promise<{ path: string }>;
}

interface Launch {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
}

function onPath(binary: string): boolean {
  try {
    execFileSync(process.platform === "win32" ? "where" : "which", [binary], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

function localBin(spec: string): string | null {
  const name = spec.slice(0, spec.lastIndexOf("@"));
  try {
    const require = createRequire(path.join(PACKAGE_ROOT, "package.json"));
    const manifest = require.resolve(`${name}/package.json`);
    const pkg = JSON.parse(fs.readFileSync(manifest, "utf8")) as { bin?: string | Record<string, string> };
    const bin = typeof pkg.bin === "string" ? pkg.bin : pkg.bin && Object.values(pkg.bin)[0];
    return bin ? path.join(path.dirname(manifest), bin) : null;
  } catch {
    return null;
  }
}

function npx(): string {
  const beside = path.join(path.dirname(process.execPath), "npx");
  return fs.existsSync(beside) ? beside : "npx";
}

function adapter(name: string, spec: string): Launch {
  const local = localBin(spec);
  if (local) return { name, command: process.execPath, args: [local], env: {} };
  return { name, command: npx(), args: ["-y", spec], env: {} };
}

export function chooseAgent(choice: AgentChoice | undefined): Launch {
  if (choice && typeof choice === "object") return { name: path.basename(choice.command), command: choice.command, args: choice.args ?? [], env: choice.env ?? {} };
  const pick = choice ?? process.env.TESTINGTERM_AGENT;
  if (pick === "claude") return adapter("claude", CLAUDE_ACP);
  if (pick === "codex") return adapter("codex", CODEX_ACP);
  const home = os.homedir();
  if (onPath("claude") || fs.existsSync(path.join(home, ".claude"))) return adapter("claude", CLAUDE_ACP);
  if (onPath("codex") || fs.existsSync(path.join(home, ".codex"))) return adapter("codex", CODEX_ACP);
  // fixme: placeholder copy
  throw new Error("verify needs Claude Code or Codex installed and signed in, or an ACP agent passed as { agent: { command, args } }");
}

function callSite(stack: string): { file: string; line: number; excerpt: string } | null {
  const own = path.resolve(PACKAGE_ROOT);
  for (const frame of stack.split("\n").slice(1)) {
    const match = /\(?((?:file:\/\/)?\/[^():]+):(\d+):\d+\)?\s*$/.exec(frame);
    if (!match) continue;
    const file = match[1].startsWith("file://") ? fileURLToPath(match[1]) : match[1];
    if (file.startsWith(own) || file.includes("node:")) continue;
    const line = Number(match[2]);
    try {
      const lines = fs.readFileSync(file, "utf8").split("\n");
      const start = Math.max(0, line - 12);
      const excerpt = lines
        .slice(start, line + 3)
        .map((text, i) => `${String(start + i + 1).padStart(4)}${start + i + 1 === line ? " >" : "  "} ${text}`)
        .join("\n");
      return { file, line, excerpt };
    } catch {
      return { file, line, excerpt: "" };
    }
  }
  return null;
}

function cliShim(dir: string): string {
  const bin = path.join(dir, ".bin");
  fs.mkdirSync(bin, { recursive: true });
  const cli = path.join(PACKAGE_ROOT, "dist", "cli", "main.js");
  const shim = path.join(bin, "testingterm");
  fs.writeFileSync(shim, `#!/bin/sh\nexec "${process.execPath}" "${cli}" "$@"\n`, { mode: 0o755 });
  return bin;
}

function prompt(terminal: Inspectable, expectation: string, options: VerifyOptions, scope: Scope, stack: string, screen: string): string {
  const id = terminal.id;
  const site = callSite(stack);
  const steps = scope.steps
    .filter((step) => step.terminal === terminal.name)
    .slice(-30)
    .map((step) => `  ${String(step.at).padStart(6)}ms  ${step.action}`)
    .join("\n");
  const interact = options.interact
    ? `
You may also interact, like a person would:
  testingterm press --id ${id} Enter            (keys: Enter, Tab, Up, ctrl+c, ...)
  testingterm type --id ${id} "text"
  testingterm click --id ${id} --text "Label"   (or: testingterm click --id ${id} <x> <y> in screenshot pixels)
  testingterm wait --id ${id} --text "Done"`
    : `
Only look; do not type, press keys or click.`;
  // fixme: placeholder copy
  return `You are checking a terminal app as one step of an automated test. Decide whether this is true:

  ${expectation}

The app is running in a terminal that testingterm controls (terminal id ${id}, command: ${terminal.command.join(" ") || "shell"}).
Inspect it with these commands:
  testingterm screen --id ${id}                  the visible text, cursor and terminal modes
  testingterm screen --id ${id} --styles         text with colors and bold/underline
  testingterm screenshot --id ${id} <file.png>   a pixel-exact image; read the PNG to see layout and colors
  testingterm scrollback --id ${id}              everything printed, including scrolled-off lines
${interact}
${site ? `\nThe check comes from ${site.file}:${site.line}${scope.name !== "script" ? ` (test "${scope.name}")` : ""}:\n${site.excerpt}\n` : ""}${steps ? `\nWhat the test did so far:\n${steps}\n` : ""}
The screen right now:
\`\`\`
${screen}
\`\`\`

When you have decided, run exactly one of these and then stop:
  testingterm report --id ${id} --pass "<one sentence: what you saw>"
  testingterm report --id ${id} --fail "<one sentence: what is wrong>"

Do not edit files. Be quick and concrete.`;
}

interface Verdict {
  pass: boolean;
  reason: string;
}

function verdictFrom(reports: unknown[], transcript: string): Verdict | null {
  for (const report of [...reports].reverse()) {
    const r = report as { pass?: unknown; reason?: unknown };
    if (typeof r?.pass === "boolean") return { pass: r.pass, reason: String(r.reason ?? "") };
  }
  const tail = transcript.slice(-2000);
  if (/\bPASS\b/.test(tail) && !/\bFAIL\b/.test(tail)) return { pass: true, reason: tail.trim().split("\n").at(-1) ?? "" };
  if (/\bFAIL\b/.test(tail)) return { pass: false, reason: tail.trim().split("\n").at(-1) ?? "" };
  return null;
}

export async function verify(terminal: Inspectable, expectation: string, options: VerifyOptions, scope: Scope, stack: string): Promise<VerifyResult> {
  const acp = await import("@agentclientprotocol/sdk");
  const started = Date.now();
  const launch = chooseAgent(options.agent);
  const screen = await terminal.text();
  const before = (await terminal.reports()).length;
  const bin = cliShim(terminal.artifacts);
  const child = spawn(launch.command, launch.args, {
    cwd: process.cwd(),
    env: { ...process.env, ...launch.env, PATH: `${bin}${path.delimiter}${process.env.PATH ?? ""}`, TESTINGTERM_ID: terminal.id },
    stdio: ["pipe", "pipe", "pipe"],
    detached: true,
  });
  const killTree = () => {
    try {
      if (child.pid) process.kill(-child.pid, "SIGTERM");
    } catch {}
    child.kill("SIGTERM");
  };
  let stderr = "";
  child.stderr!.setEncoding("utf8");
  child.stderr!.on("data", (chunk: string) => {
    stderr = (stderr + chunk).slice(-4000);
  });
  let transcript = "";
  const allowed = (request: { toolCall?: { kind?: string | null; rawInput?: unknown; title?: string | null } }) => {
    const call = request.toolCall ?? {};
    const input = (call.rawInput ?? {}) as { command?: unknown };
    const command = typeof input.command === "string" ? input.command.trim() : Array.isArray(input.command) ? input.command.join(" ") : "";
    if (command) return /^testingterm(\s|$)/.test(command) && !/[;&|`$<>]/.test(command.replace(/"[^"]*"|'[^']*'/g, ""));
    return call.kind === "read" || call.kind === "search" || call.kind === "think";
  };
  const exited = new Promise<string>((resolve) => child.once("exit", (code) => resolve(`the agent exited (${code}): ${stderr.trim().split("\n").at(-1) ?? ""}`)));
  const stream = acp.ndJsonStream(Writable.toWeb(child.stdin!), Readable.toWeb(child.stdout!) as ReadableStream<Uint8Array>);
  const connection = new acp.ClientApp({ name: "testingterm" })
    .onRequest(acp.methods.client.session.requestPermission, (ctx) => {
      const ok = allowed(ctx.params as never);
      const option = ctx.params.options.find((o) => (ok ? o.kind === "allow_once" || o.kind === "allow_always" : o.kind === "reject_once" || o.kind === "reject_always"));
      if (!option) return { outcome: { outcome: "cancelled" } };
      return { outcome: { outcome: "selected", optionId: option.optionId } };
    })
    .onNotification(acp.methods.client.session.update, (ctx) => {
      const update = ctx.params.update as { sessionUpdate?: string; content?: { type?: string; text?: string }; title?: string };
      if (update.sessionUpdate === "agent_message_chunk" && update.content?.type === "text") transcript += update.content.text ?? "";
      if (update.sessionUpdate === "tool_call" && update.title) transcript += `\n[tool] ${update.title}\n`;
    })
    .connect(stream);
  const timeout = options.timeout ?? 180_000;
  let timer: NodeJS.Timeout | undefined;
  try {
    const run = (async () => {
      await connection.agent.request(acp.methods.agent.initialize, {
        protocolVersion: acp.PROTOCOL_VERSION,
        clientCapabilities: {},
        clientInfo: { name: "testingterm", version: "0" },
      });
      const session = await connection.agent.request(acp.methods.agent.session.new, { cwd: process.cwd(), mcpServers: [] });
      if (options.model) {
        try {
          await connection.agent.request(acp.methods.agent.session.setConfigOption, { sessionId: session.sessionId, configId: "model", value: options.model } as never);
        } catch (error) {
          // fixme: placeholder copy
          throw new Error(`${launch.name} would not use model ${options.model}: ${(error as Error).message}`);
        }
      }
      if (options.effort) {
        await connection.agent.request(acp.methods.agent.session.setConfigOption, { sessionId: session.sessionId, configId: "effort", value: options.effort } as never).catch(() => {});
      }
      await connection.agent.request(acp.methods.agent.session.prompt, {
        sessionId: session.sessionId,
        prompt: [{ type: "text", text: prompt(terminal, expectation, options, scope, stack, screen) }],
      });
    })();
    const outcome = await Promise.race([
      run.then(
        () => null,
        (error: unknown) => {
          const detail = (error as { data?: { message?: string } })?.data?.message ?? (error as Error)?.message ?? String(error);
          const hint = stderr.trim().split("\n").filter(Boolean).at(-1);
          // fixme: placeholder copy
          return `${launch.name} failed: ${detail}${hint && !detail.includes(hint) ? ` (${hint})` : ""}`;
        },
      ),
      exited,
      // fixme: placeholder copy
      new Promise<string>((resolve) => (timer = setTimeout(() => resolve(`the agent did not finish within ${timeout}ms`), timeout))),
    ]);
    const reports = (await terminal.reports()).slice(before);
    const reported = verdictFrom(reports, transcript);
    // fixme: placeholder copy
    const failure = reported ? undefined : (outcome ?? "the agent finished without reporting a result");
    const verdict = reported ?? { pass: false, reason: failure! };
    const artifacts: string[] = [];
    if (!verdict.pass && options.artifacts !== false) {
      const shot = await terminal.screenshot({ name: "verify-failed" }).catch(() => null);
      if (shot) artifacts.push(shot.path);
      const notes = path.join(terminal.artifacts, `${terminal.name}-${terminal.id}-verify-${Date.now()}.md`);
      fs.writeFileSync(notes, `# ${expectation}\n\nresult: fail\nreason: ${verdict.reason}\nagent: ${launch.name}\n\n## screen\n\n\`\`\`\n${await terminal.text().catch(() => screen)}\n\`\`\`\n\n## agent transcript\n\n${transcript}\n`);
      artifacts.push(notes);
    }
    return { pass: verdict.pass, reason: verdict.reason, agent: launch.name, durationMs: Date.now() - started, artifacts, ...(failure ? { error: failure } : {}) };
  } finally {
    clearTimeout(timer);
    connection.close();
    killTree();
    child.stdin?.destroy();
    child.stdout?.destroy();
    child.stderr?.destroy();
    child.unref();
  }
}
