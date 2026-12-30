import { spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const out = (s) => process.stdout.write(s);
const token = process.env.OSC7577_TOKEN;
const state = path.join(process.env.HOME, ".resume-fixture-count");
let count = process.argv.includes("--resume") ? Number(fs.readFileSync(state, "utf8")) : 0;
let last = "start";
const fingerprint = token ? `${token.length}:${crypto.createHash("sha256").update(token).digest("hex").slice(0, 12)}` : "none";

function report(keys, mac, pid = process.pid) {
  if (!token) return;
  const body = `pid=${pid}:time=${Math.floor(Date.now() / 1000)}:${keys}`;
  out(`\x1b]7577;${body}:mac=${mac ?? crypto.createHash("sha256").update(`${body}:${token}`).digest("hex")}\x1b\\`);
}

const argv = (...words) => `argv=${words.map((w) => Buffer.from(w).toString("base64")).join(",")}`;
const resumeArgv = argv(process.execPath, process.argv[1], "--resume");

function show() {
  out(`\x1b[2J\x1b[Hcount:${count} last:${last}\r\ntoken:${fingerprint}\r\ncwd:${process.cwd()}\r\n`);
}

function save() {
  fs.writeFileSync(state, String(count));
  report(resumeArgv);
}

process.stdin.setRawMode(true);
// Reads and writes fail when the terminal closes. Node would hang reporting that to a terminal that is gone.
for (const stream of [process.stdin, process.stdout]) stream.on("error", () => process.exit(0));
process.on("SIGHUP", () => {
  if (!process.env.RESUME_FIXTURE_SAVE_ON_HUP) process.exit(0);
  setTimeout(() => {
    fs.writeFileSync(state, String(count + 100));
    process.exit(0);
  }, 300);
});
save();
show();
process.stdin.on("data", (data) => {
  last = data.toString();
  if (last === "a") {
    count++;
    save();
  }
  if (last === "b") report(resumeArgv, "0".repeat(64));
  if (last === "r") report(argv("./run.sh"));
  if (last === "c") report(`${resumeArgv}:cwd=${Buffer.from("/no/such/dir").toString("base64")}`);
  if (last === "q") {
    report("clear=1");
    process.exit(0);
  }
  if (last === "x") process.exit(0);
  if (last === "d") {
    const outside = spawn("sleep", ["30"], { detached: true, stdio: "ignore" });
    outside.unref();
    report(resumeArgv, undefined, outside.pid);
    last = `d${outside.pid}`;
  }
  show();
});
setTimeout(() => process.exit(0), 30000);
