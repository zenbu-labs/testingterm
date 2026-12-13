// Speaks the kitty clipboard protocol (OSC 5522) and prints what the terminal answers, one line per reply.
import { createHash } from "node:crypto";

const out = (s) => process.stdout.write(s);
const b64 = (s) => Buffer.from(s).toString("base64");
const unb64 = (s) => Buffer.from(s, "base64").toString();
const osc = (meta, payload) => out(`\x1b]5522;${meta}${payload === undefined ? "" : `;${payload}`}\x1b\\`);
const read = (mimes, extra = "") => osc(`type=read${extra}`, b64(mimes));

process.stdin.setRawMode(true);
out("\x1b[?5522$p");
if (process.argv.includes("--enable")) out("\x1b[?2004h\x1b[?5522h");
out("\x1b[?5522$p");

let pending = "";
let reply = null;
let lastPw = "";
const finish = () => {
  const r = reply;
  reply = null;
  const ids = [...new Set(r.ids)].join(",");
  const parts = Object.entries(r.data).map(([mime, buf]) => (mime === "." ? `list=${JSON.stringify(buf.toString())}` : `${mime}=${buf.length}:${createHash("sha256").update(buf).digest("hex").slice(0, 12)}`));
  out(`read ${r.status}${ids ? ` id=${ids}` : ""}${r.pw ? " event" : ""} ${parts.join(" ")} packets=${r.packets}\r\n`);
  if (r.pw && r.data["."]) {
    const types = r.data["."].toString().trim().split(" ").filter((t) => t && t !== "text/plain");
    const wanted = (process.argv.includes("--text") ? ["text/plain"] : types.length ? types : ["text/plain"]).join(" ");
    read(wanted, `:pw=${b64(r.pw)}:name=${b64("Paste event")}`);
  }
};

function packet(meta, payload) {
  const fields = Object.fromEntries(meta.split(":").map((kv) => [kv.slice(0, kv.indexOf("=")), kv.slice(kv.indexOf("=") + 1)]));
  if (fields.type === "write") return out(`write ${fields.status}${fields.id ? ` id=${fields.id}` : ""}\r\n`);
  if (fields.type !== "read") return;
  reply ??= { status: "", data: {}, ids: [], packets: 0, pw: "" };
  reply.packets++;
  if (fields.id) reply.ids.push(fields.id);
  if (fields.pw) reply.pw = lastPw = unb64(fields.pw);
  if (fields.status === "DATA") {
    const mime = unb64(fields.mime);
    reply.data[mime] = Buffer.concat([reply.data[mime] ?? Buffer.alloc(0), Buffer.from(payload ?? "", "base64")]);
  } else if (fields.status === "OK") reply.status = "OK";
  else {
    if (fields.status !== "DONE") reply.status = fields.status;
    finish();
  }
}

process.stdin.on("data", (data) => {
  pending += data.toString("latin1");
  for (;;) {
    const mode = /\x1b\[\?5522;(\d)\$y/.exec(pending);
    if (mode) {
      out(`mode 5522: ${mode[1]}\r\n`);
      pending = pending.slice(0, mode.index) + pending.slice(mode.index + mode[0].length);
      continue;
    }
    const paste = /\x1b\[200~([\s\S]*?)\x1b\[201~/.exec(pending);
    if (paste) {
      out(`bracketed paste: ${JSON.stringify(paste[1])}\r\n`);
      pending = pending.slice(0, paste.index) + pending.slice(paste.index + paste[0].length);
      continue;
    }
    const start = pending.indexOf("\x1b]5522;");
    if (start !== -1) {
      const end = pending.indexOf("\x1b\\", start);
      if (end === -1) break;
      const body = pending.slice(start + 7, end);
      pending = pending.slice(0, start) + pending.slice(end + 2);
      const semi = body.indexOf(";");
      packet(semi === -1 ? body : body.slice(0, semi), semi === -1 ? undefined : body.slice(semi + 1));
      continue;
    }
    if (pending.includes("\x1b")) break;
    for (const key of pending) command(key);
    pending = "";
    break;
  }
});

function command(key) {
  if (key === "l") read(".");
  if (key === "t") read("text/plain");
  if (key === "b") read(". image/png text/plain");
  if (key === "i") read(". text/plain", ":id=req-7");
  if (key === "p") read("text/plain", ":loc=primary");
  if (key === "r") read("text/plain", `:pw=${b64(lastPw)}:name=${b64("Paste event")}`);
  // Asks for the image, then reads nothing for three seconds.
  if (key === "s") {
    read("image/png");
    process.stdin.pause();
    out("not reading\r\n");
    setTimeout(() => process.stdin.resume(), 3000);
  }
  if (key === "w") {
    const image = Buffer.alloc(10000, 7);
    osc("type=write:id=w1");
    for (let i = 0; i < image.length; i += 3000) osc(`type=wdata:mime=${b64("image/png")}`, image.subarray(i, i + 3000).toString("base64"));
    osc(`type=wdata:mime=${b64("text/plain")}`, b64("written by the program"));
    osc("type=wdata");
  }
  if (key === "x") osc("type=write"), osc(`type=wdata:mime=${b64("text/plain")}`, "!!not base64!!"), osc("type=wdata");
  if (key === "q") process.exit(0);
}
setTimeout(() => process.exit(0), 20000);
