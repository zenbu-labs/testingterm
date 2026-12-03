import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { installPaths, installed } from "../install.ts";
import { PACKAGE_ROOT, STATE_DIR } from "../paths.ts";
import type { Args } from "./args.ts";

const AGENTS = [
  { name: "Claude Code", dir: ".claude", skills: ".claude/skills" },
  { name: "Codex", dir: ".codex", skills: ".codex/skills" },
  { name: "Cursor", dir: ".cursor", skills: ".cursor/skills" },
  { name: "Gemini", dir: ".gemini", skills: ".gemini/skills" },
];

function skillSource(): string {
  const shipped = path.join(PACKAGE_ROOT, "skill", "testingterm");
  if (!installed()) return shipped;
  fs.rmSync(installPaths.skill, { recursive: true, force: true });
  fs.mkdirSync(installPaths.skill, { recursive: true });
  fs.cpSync(shipped, path.join(installPaths.skill, "testingterm"), { recursive: true });
  return path.join(installPaths.skill, "testingterm");
}

function ask(question: string): string | null {
  let tty: number;
  try {
    tty = fs.openSync("/dev/tty", "r+");
  } catch {
    return null;
  }
  try {
    fs.writeSync(tty, question);
    const byte = Buffer.alloc(1);
    let line = "";
    for (;;) {
      let read: number;
      try {
        read = fs.readSync(tty, byte, 0, 1, null);
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code === "EAGAIN") continue;
        throw error;
      }
      if (read === 0 || byte.toString() === "\n") break;
      line += byte.toString();
    }
    return line;
  } finally {
    fs.closeSync(tty);
  }
}

function link(target: string, at: string): "linked" | "kept" {
  const existing = fs.lstatSync(at, { throwIfNoEntry: false });
  if (existing && !existing.isSymbolicLink()) return "kept";
  fs.mkdirSync(path.dirname(at), { recursive: true });
  fs.rmSync(at, { force: true });
  fs.symlinkSync(target, at);
  return "linked";
}

export function linkSkill(): { agents: string[]; kept: string[] } {
  const source = skillSource();
  const home = os.homedir();
  const agents: string[] = [];
  const kept: string[] = [];
  for (const agent of AGENTS) {
    if (!fs.existsSync(path.join(home, agent.dir))) continue;
    const at = path.join(home, agent.skills, "testingterm");
    if (link(source, at) === "linked") agents.push(agent.name);
    else kept.push(at);
  }
  const shared = path.join(process.env.AGENT_SKILLS_HOME ?? path.join(home, ".agents", "skills"), "testingterm");
  if (link(source, shared) === "kept") kept.push(shared);
  fs.mkdirSync(STATE_DIR, { recursive: true });
  fs.writeFileSync(path.join(STATE_DIR, "skill-choice"), "yes\n");
  return { agents, kept };
}

export async function setupCommand(args: Args): Promise<number> {
  const yes = args.flag("--yes", "-y");
  const quietIfDeclined = args.flag("--from-installer");
  args.positional();
  if (!yes) {
    // fixme: placeholder copy
    const answer = ask("Install the testingterm skill so your coding agents know how to test terminal apps (recommended)? [Y/n] ");
    if (answer === null && quietIfDeclined) return 0;
    if (answer !== null && !/^(y|yes|)$/i.test(answer.trim())) {
      fs.mkdirSync(STATE_DIR, { recursive: true });
      fs.writeFileSync(path.join(STATE_DIR, "skill-choice"), "no\n");
      // fixme: placeholder copy
      if (!quietIfDeclined) process.stdout.write("skipped the skill; run testingterm setup any time to add it\n");
      return 0;
    }
  }
  const { agents, kept } = linkSkill();
  // fixme: placeholder copy
  process.stdout.write(`installed the testingterm skill${agents.length ? ` for ${agents.join(", ")}` : ""} and in ~/.agents/skills\n`);
  for (const file of kept) {
    // fixme: placeholder copy
    process.stdout.write(`left ${file} alone because it is not a link testingterm made\n`);
  }
  return 0;
}
