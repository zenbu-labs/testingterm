import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { parseArgs } from "node:util";

const ROOT = path.resolve(import.meta.dirname, "..");
const { values } = parseArgs({
  options: {
    port: { type: "string", default: "4790" },
    host: { type: "string", default: "127.0.0.1" },
    dir: { type: "string", default: path.join(ROOT, "out", "releases") },
  },
});
const DIR = path.resolve(values.dir!);
fs.mkdirSync(DIR, { recursive: true });

const log = (text: string) => console.log(`${new Date().toISOString().slice(11, 23)}  ${text}`);
const types: Record<string, string> = { ".json": "application/json", ".sh": "text/x-shellscript", ".gz": "application/gzip" };

const server = http.createServer((req, res) => {
  const started = performance.now();
  const key = decodeURIComponent(new URL(req.url ?? "/", "http://releases").pathname)
    .replace(/^\/(install\/?)?/, "")
    .replace(/^$/, "v1/stable/install.sh");
  res.on("finish", () => log(`${req.method} /${key} → ${res.statusCode} in ${Math.round(performance.now() - started)}ms`));
  const file = path.join(DIR, key);
  if ((req.method !== "GET" && req.method !== "HEAD") || !file.startsWith(DIR) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    return res.writeHead(req.method === "GET" || req.method === "HEAD" ? 404 : 405).end();
  }
  const body = fs.readFileSync(file);
  res.writeHead(200, { "content-type": types[path.extname(key)] ?? "application/octet-stream", "content-length": body.length });
  res.end(req.method === "HEAD" ? undefined : body);
});

server.listen(Number(values.port), values.host, () => {
  log(`releases from ${DIR} on http://${values.host}:${values.port}`);
});
