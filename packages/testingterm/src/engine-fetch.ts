import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { gunzipSync } from "node:zlib";

export const ENGINES = ["testingterm-engine", "testingterm-engine-headed"];
const RETRY_DELAYS = [1000, 2000, 4000, 8000, 15000];
// Everything, retries and a slow download included, must finish in this time; paths.ts gives the child a little longer.
const DEADLINE_MS = 90_000;

const OFFLINE = ["ECONNREFUSED", "ENOTFOUND", "EAI_AGAIN", "ENETUNREACH", "EHOSTUNREACH"];

class Retry extends Error {}

export function registryUrl(env: NodeJS.ProcessEnv = process.env): string {
  return (env.npm_config_registry || env.NPM_CONFIG_REGISTRY || "https://registry.npmjs.org").replace(/\/+$/, "");
}

function unreachable(url: string, error: unknown): Error {
  const cause = (error as Error).cause as (Error & { code?: string }) | undefined;
  const reason = cause?.code ?? cause?.message ?? (error as Error).message;
  // fixme: placeholder copy
  const message = `could not reach ${new URL(url).origin}: ${reason}`;
  return OFFLINE.includes(cause?.code ?? "") ? new Error(message) : new Retry(message);
}

async function get(url: string, deadline: number, accept?: string): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(url, { headers: accept ? { accept } : {}, signal: AbortSignal.timeout(Math.max(1, deadline - Date.now())) });
  } catch (error) {
    throw unreachable(url, error);
  }
  if (response.ok) return response;
  // fixme: placeholder copy
  const message = `${url} answered ${response.status} ${response.statusText}`.trim();
  if (response.status === 404 || response.status === 429 || response.status >= 500) throw new Retry(message);
  throw new Error(message);
}

async function resolve(registry: string, name: string, version: string, deadline: number): Promise<{ tarball: string; integrity: string }> {
  const response = await get(`${registry}/${name.replace("/", "%2f")}`, deadline, "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8");
  const packument = (await response.json()) as { versions?: Record<string, { dist?: { tarball?: string; integrity?: string } }> };
  const dist = packument.versions?.[version]?.dist;
  // fixme: placeholder copy
  if (!dist) throw new Retry(`the registry has no ${name}@${version} yet`);
  const integrity = dist.integrity?.split(/\s+/).find((entry) => entry.startsWith("sha512-"));
  // fixme: placeholder copy
  if (!dist.tarball || !integrity) throw new Error(`the registry lists no tarball with a sha512 integrity for ${name}@${version}`);
  return { tarball: dist.tarball, integrity };
}

function tarString(block: Buffer, start: number, length: number): string {
  const field = block.subarray(start, start + length);
  const end = field.indexOf(0);
  return field.subarray(0, end === -1 ? length : end).toString("utf8");
}

// A tar reader for the npm tarball: it returns only regular files, by their path inside the archive.
export function readTar(archive: Buffer): Map<string, Buffer> {
  const files = new Map<string, Buffer>();
  let longName: string | null = null;
  for (let offset = 0; offset + 512 <= archive.length; ) {
    const header = archive.subarray(offset, offset + 512);
    if (header.every((byte) => byte === 0)) break;
    const sizeField = tarString(header, 124, 12).trim();
    // fixme: placeholder copy
    if (!/^[0-7]*$/.test(sizeField)) throw new Error("the engine tarball has an entry with an unreadable size");
    const size = Number.parseInt(sizeField || "0", 8);
    const start = offset + 512;
    // fixme: placeholder copy
    if (start + size > archive.length) throw new Error("the engine tarball is truncated");
    const body = archive.subarray(start, start + size);
    offset = start + Math.ceil(size / 512) * 512;
    const type = String.fromCharCode(header[156] || 48);
    if (type === "x") {
      const pax = body.toString("utf8").match(/(?:^|\n)\d+ path=([^\n]*)\n/);
      longName = pax ? pax[1] : longName;
      continue;
    }
    if (type === "L") {
      longName = tarString(body, 0, body.length);
      continue;
    }
    if (type === "g") continue;
    const prefix = tarString(header, 257, 6) === "ustar" && header[262] === 0 ? tarString(header, 345, 155) : "";
    const name = longName ?? (prefix ? `${prefix}/${tarString(header, 0, 100)}` : tarString(header, 0, 100));
    longName = null;
    // fixme: placeholder copy
    if (name.startsWith("/") || name.split(/[\\/]/).includes("..")) throw new Error(`the engine tarball has an unsafe path: ${JSON.stringify(name)}`);
    if (type === "0") files.set(name, body);
  }
  return files;
}

export function unpackEngines(gzipped: Buffer): Map<string, Buffer> {
  const files = readTar(gunzipSync(gzipped));
  const engines = new Map<string, Buffer>();
  for (const name of ENGINES) {
    const body = files.get(`package/bin/${name}`);
    // fixme: placeholder copy
    if (!body) throw new Error(`the engine tarball has no bin/${name}`);
    engines.set(name, body);
  }
  return engines;
}

function install(engines: Map<string, Buffer>, dest: string) {
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  for (const entry of fs.readdirSync(path.dirname(dest))) {
    const stale = path.join(path.dirname(dest), entry);
    const modified = entry.endsWith(".tmp") ? fs.statSync(stale, { throwIfNoEntry: false })?.mtimeMs : undefined;
    if (modified !== undefined && Date.now() - modified > 10 * 60_000) fs.rmSync(stale, { recursive: true, force: true });
  }
  const staging = `${dest}.${process.pid}-${randomBytes(4).toString("hex")}.tmp`;
  fs.mkdirSync(staging);
  try {
    for (const [name, body] of engines) fs.writeFileSync(path.join(staging, name), body, { mode: 0o755 });
    const complete = () => ENGINES.every((name) => fs.existsSync(path.join(dest, name)));
    try {
      fs.renameSync(staging, dest);
    } catch (error) {
      // Another process finished the same download first; its copy is identical.
      if (complete()) return;
      fs.rmSync(dest, { recursive: true, force: true });
      try {
        fs.renameSync(staging, dest);
      } catch (again) {
        if (!complete()) throw again;
      }
    }
  } finally {
    fs.rmSync(staging, { recursive: true, force: true });
  }
}

export async function fetchEngines(options: { registry: string; name: string; version: string; dest: string }) {
  const started = Date.now();
  const deadline = started + DEADLINE_MS;
  for (let attempt = 0; ; attempt++) {
    try {
      const { tarball, integrity } = await resolve(options.registry, options.name, options.version, deadline);
      const response = await get(tarball, deadline);
      const body = await response.arrayBuffer().then(Buffer.from, (error: unknown) => {
        throw unreachable(tarball, error);
      });
      const actual = `sha512-${createHash("sha512").update(body).digest("base64")}`;
      // fixme: placeholder copy
      if (actual !== integrity) throw new Error(`${path.basename(new URL(tarball).pathname)} does not match the registry's integrity (expected ${integrity}, got ${actual})`);
      install(unpackEngines(body), options.dest);
      return;
    } catch (error) {
      if (!(error instanceof Retry)) throw error;
      if (attempt >= RETRY_DELAYS.length || Date.now() + RETRY_DELAYS[attempt] >= deadline) {
        // fixme: placeholder copy
        throw new Error(`${error.message} (tried ${attempt + 1} times over ${Math.round((Date.now() - started) / 1000)}s)`);
      }
      await sleep(RETRY_DELAYS[attempt]);
    }
  }
}

function isMain(): boolean {
  try {
    return import.meta.filename === fs.realpathSync(process.argv[1] ?? "");
  } catch {
    return false;
  }
}

if (isMain()) {
  const [name, version, dest] = process.argv.slice(2);
  fetchEngines({ registry: registryUrl(), name, version, dest }).then(
    () => {},
    (error: Error) => {
      process.stdout.write(error.message);
      process.exitCode = 1;
    },
  );
}
