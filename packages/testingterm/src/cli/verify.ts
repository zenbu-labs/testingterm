import { connectSocket } from "../engine.ts";
import { findInstance } from "../instances.ts";
import type { Args } from "./args.ts";
import { UsageError } from "./args.ts";

export async function verifyCommand(args: Args): Promise<number> {
  const agent = args.value("--agent");
  const model = args.value("--model");
  const effort = args.value("--effort");
  const interact = args.flag("--interact");
  const timeout = args.number("--timeout");
  const json = args.flag("--json");
  const expectation = args.positional().join(" ");
  // fixme: placeholder copy
  if (!expectation) throw new UsageError("needs what should be true, like \"the menu lists three items\"");
  if (agent && agent !== "claude" && agent !== "codex") throw new UsageError("--agent must be claude or codex");
  const record = findInstance(undefined);
  const { attach } = await import("../attach.ts");
  const terminal = await attach(record, connectSocket);
  const { verify } = await import("../ai.ts");
  const { rootScope } = await import("../context.ts");
  const result = await verify(terminal, expectation, { agent: agent as "claude" | "codex" | undefined, model, effort, interact, timeout }, rootScope, "");
  terminal.detach();
  if (json) process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
  // fixme: placeholder copy
  else process.stdout.write(`${result.error ? "error" : result.pass ? "pass" : "fail"} (${result.agent}, ${Math.round(result.durationMs / 1000)}s): ${result.reason}${result.artifacts.length ? `\n${result.artifacts.join("\n")}` : ""}\n`);
  return result.error ? 2 : result.pass ? 0 : 1;
}
