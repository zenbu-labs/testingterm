import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { gzipSync } from "node:zlib";

import { readTar, unpackEngines } from "../dist/engine-fetch.js";

const root = path.resolve(import.meta.dirname, "..");
const target = `${process.platform}-${process.arch}`;
const pkg = `@zenbu-labs/testingterm-${target}`;
const version = "9.9.9-test";
const work = fs.mkdtempSync(path.join(os.tmpdir(), "testingterm-fetch-"));
const builtEngines = path.join(root, "..", "..", "engine", "target", "release");

function tar(entries) {
  const blocks = [];
  for (const { name, body = Buffer.alloc(0), type = "0", mode = 0o644 } of entries) {
    const header = Buffer.alloc(512);
    header.write(name, 0, 100);
    header.write(`${mode.toString(8).padStart(7, "0")}\0`, 100);
    header.write(`${body.length.toString(8).padStart(11, "0")}\0`, 124);
    header.write(type, 156);
    header.write("ustar\0", 257);
    header.write("00", 263);
    header.fill(" ", 148, 156);
    let sum = 0;
    for (const byte of header) sum += byte;
    header.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148);
    blocks.push(header, body, Buffer.alloc((512 - (body.length % 512)) % 512));
  }
  return gzipSync(Buffer.concat([...blocks, Buffer.alloc(1024)]));
}

const engineTarball = tar([
  { name: "package/package.json", body: Buffer.from(JSON.stringify({ name: pkg, version })) },
  { name: "package/LICENSE", body: Buffer.from("MIT") },
  { name: "package/bin/testingterm-engine", body: fs.readFileSync(path.join(builtEngines, "testingterm-engine")), mode: 0o755 },
  { name: "package/bin/testingterm-engine-headed", body: fs.readFileSync(path.join(builtEngines, "testingterm-engine-headed")), mode: 0o755 },
]);
const integrity = (body) => `sha512-${createHash("sha512").update(body).digest("base64")}`;

// A copy of the built package with no platform package and no engine next to it, like an npm install whose optional engine download failed.
const install = path.join(work, "node_modules", "testingterm");
fs.mkdirSync(install, { recursive: true });
fs.cpSync(path.join(root, "dist"), path.join(install, "dist"), { recursive: true });
fs.writeFileSync(path.join(install, "package.json"), JSON.stringify({ name: "testingterm", version, type: "module", main: "./dist/index.js" }));
fs.writeFileSync(
  path.join(work, "hello.test.mjs"),
  `import { test } from "testingterm";\ntest("hello", async ({ launch }) => {\n  const term = launch("echo hello from the engine");\n  await term.waitForText("hello from the engine");\n});\n`,
);

async function registry({ tarballStatuses = [], wrongIntegrity = false } = {}) {
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push(req.url);
    const base = `http://127.0.0.1:${server.address().port}`;
    if (req.url === `/${pkg.replace("/", "%2f")}`) {
      const dist = { tarball: `${base}/${pkg}/-/engine.tgz`, integrity: wrongIntegrity ? integrity(Buffer.from("something else")) : integrity(engineTarball) };
      res.setHeader("content-type", "application/json");
      return res.end(JSON.stringify({ name: pkg, versions: { [version]: { name: pkg, version, dist } } }));
    }
    if (req.url === `/${pkg}/-/engine.tgz`) {
      const status = tarballStatuses.shift() ?? 200;
      if (status === "drop") {
        res.writeHead(200, { "content-length": engineTarball.length });
        res.write(engineTarball.subarray(0, 1000));
        return res.destroy();
      }
      res.statusCode = status;
      return res.end(status === 200 ? engineTarball : "not found");
    }
    res.statusCode = 404;
    res.end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { url: `http://127.0.0.1:${server.address().port}`, requests, close: () => new Promise((resolve) => server.close(resolve)) };
}

function run(registryUrl, state) {
  const env = { ...process.env, npm_config_registry: registryUrl, TESTINGTERM_STATE_DIR: state, NO_COLOR: "1" };
  delete env.TESTINGTERM_ENGINE;
  delete env.TESTINGTERM_HEADED_ENGINE;
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [path.join(install, "dist", "cli", "main.js"), "run", path.join(work, "hello.test.mjs")], { cwd: work, env });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    child.on("exit", (status) => resolve({ status, stdout, stderr }));
  });
}

const freshState = () => fs.mkdtempSync(path.join(work, "state-"));
const cached = (state, name = "testingterm-engine") => path.join(state, "engines", version, target, name);

test("a missing engine is downloaded from the registry, verified, cached, and used", async () => {
  const server = await registry();
  const state = freshState();
  try {
    const first = await run(server.url, state);
    assert.equal(first.status, 0, first.stdout + first.stderr);
    assert.match(first.stderr, new RegExp(`downloading it from the npm registry`));
    for (const name of ["testingterm-engine", "testingterm-engine-headed"]) {
      assert.equal(fs.statSync(cached(state, name)).mode & 0o777, 0o755);
    }
    assert.deepEqual(fs.readdirSync(path.join(state, "engines", version)), [target]);
    const second = await run(server.url, state);
    assert.equal(second.status, 0, second.stdout + second.stderr);
    assert.doesNotMatch(second.stderr, /downloading/);
    assert.equal(server.requests.filter((url) => url.endsWith(".tgz")).length, 1);
  } finally {
    await server.close();
  }
});

test("two first runs at once both get the engine", async () => {
  const server = await registry();
  const state = freshState();
  try {
    const results = await Promise.all([run(server.url, state), run(server.url, state)]);
    for (const result of results) assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.deepEqual(fs.readdirSync(path.join(state, "engines", version)), [target]);
  } finally {
    await server.close();
  }
});

test("a cached engine folder with a binary missing is replaced by a complete download", async () => {
  const server = await registry();
  const state = freshState();
  fs.mkdirSync(path.dirname(cached(state)), { recursive: true });
  fs.writeFileSync(cached(state, "testingterm-engine-headed"), "partial");
  try {
    const result = await run(server.url, state);
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.ok(fs.statSync(cached(state, "testingterm-engine-headed")).size > 1000);
  } finally {
    await server.close();
  }
});

test("a tarball the CDN does not have yet is retried until it appears", async () => {
  const server = await registry({ tarballStatuses: [404] });
  try {
    const result = await run(server.url, freshState());
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.equal(server.requests.filter((url) => url.endsWith(".tgz")).length, 2);
  } finally {
    await server.close();
  }
});

test("a download cut off halfway is retried", async () => {
  const server = await registry({ tarballStatuses: ["drop"] });
  try {
    const result = await run(server.url, freshState());
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.equal(server.requests.filter((url) => url.endsWith(".tgz")).length, 2);
  } finally {
    await server.close();
  }
});

test("a tarball that does not match the registry's integrity is refused", async () => {
  const server = await registry({ wrongIntegrity: true });
  const state = freshState();
  try {
    const result = await run(server.url, state);
    assert.equal(result.status, 1);
    assert.match(result.stdout, /does not match the registry's integrity/);
    assert.match(result.stdout, new RegExp(`testingterm ${version} is installed without its terminal engine for ${target}: the install is incomplete`));
    assert.match(result.stdout, new RegExp(`npm install testingterm@${version}`));
    assert.match(result.stdout, /TESTINGTERM_ENGINE/);
    assert.equal(server.requests.filter((url) => url.endsWith(".tgz")).length, 1);
    assert.equal(fs.existsSync(path.join(state, "engines")), false);
  } finally {
    await server.close();
  }
});

test("offline, the error says the install is incomplete and how to fix it", async () => {
  const server = await registry();
  const url = server.url;
  await server.close();
  const started = Date.now();
  const result = await run(url, freshState());
  assert.equal(result.status, 1);
  assert.ok(Date.now() - started < 10_000);
  assert.match(result.stdout, /Downloading it failed: could not reach http:\/\/127\.0\.0\.1:\d+: ECONNREFUSED/);
  assert.match(result.stdout, new RegExp(`To fix it, install testingterm again: npm install testingterm@${version}`));
  assert.doesNotMatch(result.stdout, /pnpm engine/);
});

test("the tarball reader refuses unsafe paths and takes only the engine binaries", () => {
  const traversal = tar([{ name: "package/../../../evil", body: Buffer.from("x") }]);
  assert.throws(() => unpackEngines(traversal), /unsafe path/);
  assert.throws(() => unpackEngines(tar([{ name: "/etc/evil", body: Buffer.from("x") }])), /unsafe path/);
  const linked = tar([
    { name: "package/bin/testingterm-engine", type: "2" },
    { name: "package/bin/testingterm-engine-headed", body: Buffer.from("h") },
  ]);
  assert.throws(() => unpackEngines(linked), /no bin\/testingterm-engine/);
  const extra = tar([
    { name: "package/bin/testingterm-engine", body: Buffer.from("e") },
    { name: "package/bin/testingterm-engine-headed", body: Buffer.from("h") },
    { name: "package/bin/other", body: Buffer.from("o") },
  ]);
  assert.deepEqual([...unpackEngines(extra).keys()], ["testingterm-engine", "testingterm-engine-headed"]);
  assert.deepEqual([...readTar(Buffer.alloc(1024)).keys()], []);
});
