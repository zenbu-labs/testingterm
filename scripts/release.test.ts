import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

import { publishRelease, type GhResult } from "./github-release.ts";
import { classify, publishAll, publishWithRetry, TARBALL_WAIT_MS, type Package, type PublishDeps } from "./npm-publish.ts";
import { RETRY_DELAYS_MS, type RetryDeps } from "./retry.ts";
import { r2Store, type Send } from "./store.ts";

const TLOG = "npm error code TLOG_CREATE_ENTRY_ERROR\nnpm error error creating tlog entry - (500) unexpected result from transparency log\n";
const STAGED = 'npm error code E409\nnpm error 409 Conflict - PUT https://registry.npmjs.org/@zenbu-labs%2ftestingterm-darwin-arm64 - Cannot publish over previously staged version "0.0.22".\n';

test("classify sorts npm publish failures into transient, already published and fatal", () => {
  assert.equal(classify(0, ""), "published");
  assert.equal(classify(1, TLOG), "transient");
  assert.equal(classify(1, "npm error code E503\nnpm error 503 Service Unavailable - PUT https://registry.npmjs.org/testingterm"), "transient");
  assert.equal(classify(1, "npm error code ECONNRESET\nnpm error network aborted"), "transient");
  assert.equal(classify(1, "npm error code ETIMEDOUT"), "transient");
  assert.equal(classify(1, STAGED), "already-published");
  assert.equal(classify(1, "npm error 403 Forbidden - You cannot publish over the previously published versions: 0.0.25."), "already-published");
  assert.equal(classify(1, "npm error code ENEEDAUTH\nnpm error need auth"), "fatal");
  assert.equal(classify(1, "npm error code E422\nnpm error 422 Unprocessable Entity - Error verifying sigstore provenance bundle"), "fatal");
  assert.equal(classify(1, "npm error code E404\nnpm error 404 Not Found - PUT https://registry.npmjs.org/testingterm"), "fatal");
  assert.equal(classify(1, "npm notice 5.7MB bin/engine (512)\nnpm error code ENEEDAUTH"), "fatal");
});

function fake(script: Record<string, Array<{ code: number; output: string } | "lands">>, initial: string[] = [], tarballDelay = 0) {
  const versions = new Set(initial);
  const publishedAt = new Map<string, number>(initial.map((name) => [name, -Infinity]));
  const events: string[] = [];
  let clock = 0;
  const deps: PublishDeps = {
    registry: {
      async hasVersion(name) {
        return versions.has(name);
      },
      async hasTarball(name) {
        const at = publishedAt.get(name);
        return at !== undefined && clock - at >= tarballDelay;
      },
    },
    async publish(dir) {
      const next = script[dir]?.shift() ?? { code: 0, output: "" };
      if (next === "lands" || next.code === 0) {
        versions.add(dir);
        publishedAt.set(dir, clock);
      }
      events.push(`publish ${dir}`);
      return next === "lands" ? { code: 1, output: "npm error code E502\nnpm error 502 Bad Gateway" } : next;
    },
    async sleep(ms) {
      events.push(`sleep ${ms}`);
      clock += ms;
    },
    log() {},
    now: () => clock,
  };
  return { deps, events, versions };
}

const pkg = (name: string): Package => ({ dir: name, name, version: "1.2.3" });

test("a transient TLOG 500 is retried with backoff until the publish goes through", async () => {
  const { deps, events } = fake({ a: [{ code: 1, output: TLOG }, { code: 1, output: TLOG }] });
  assert.equal(await publishWithRetry(pkg("a"), deps), "published");
  assert.deepEqual(events, ["publish a", `sleep ${RETRY_DELAYS_MS[0]}`, "publish a", `sleep ${RETRY_DELAYS_MS[1]}`, "publish a"]);
});

test("a version the registry already has is skipped without publishing", async () => {
  const { deps, events } = fake({}, ["a"]);
  assert.equal(await publishWithRetry(pkg("a"), deps), "already-published");
  assert.deepEqual(events, []);
});

test("a 409 for a version an earlier run staged counts as published", async () => {
  const { deps, events } = fake({ a: [{ code: 1, output: STAGED }] });
  assert.equal(await publishWithRetry(pkg("a"), deps), "already-published");
  assert.deepEqual(events, ["publish a"]);
});

test("a 5xx after the registry accepted the package is not published twice", async () => {
  const { deps, events } = fake({ a: ["lands"] });
  assert.equal(await publishWithRetry(pkg("a"), deps), "already-published");
  assert.deepEqual(events, ["publish a", `sleep ${RETRY_DELAYS_MS[0]}`]);
});

test("a failure that is not transient fails at once", async () => {
  const { deps, events } = fake({ a: [{ code: 1, output: "npm error code ENEEDAUTH" }] });
  await assert.rejects(publishWithRetry(pkg("a"), deps), /not transient/);
  assert.deepEqual(events, ["publish a"]);
});

test("retries stop after the last backoff step", async () => {
  const { deps, events } = fake({ a: Array.from({ length: 20 }, () => ({ code: 1, output: TLOG })) });
  await assert.rejects(publishWithRetry(pkg("a"), deps), new RegExp(`after ${RETRY_DELAYS_MS.length + 1} attempts`));
  assert.equal(events.filter((e) => e === "publish a").length, RETRY_DELAYS_MS.length + 1);
});

test("testingterm is published only once every engine tarball downloads", async () => {
  const { deps, events } = fake({ linux: [{ code: 1, output: TLOG }] }, ["darwin"], 30_000);
  await publishAll([pkg("darwin"), pkg("linux")], pkg("testingterm"), deps);
  assert.deepEqual(events, ["publish linux", `sleep ${RETRY_DELAYS_MS[0]}`, "publish linux", "sleep 15000", "sleep 15000", "publish testingterm", "sleep 15000", "sleep 15000"]);
});

test("a testingterm that npm staged but never serves fails the release", async () => {
  const { deps } = fake({ testingterm: [{ code: 1, output: STAGED }] }, ["darwin"]);
  await assert.rejects(publishAll([pkg("darwin")], pkg("testingterm"), deps), /still answers 404 for testingterm@1.2.3/);
});

test("testingterm is not published when an engine tarball never downloads", async () => {
  const { deps, events } = fake({}, [], Infinity);
  await assert.rejects(publishAll([pkg("linux")], pkg("testingterm"), deps), /still answers 404/);
  assert.ok(!events.includes("publish testingterm"));
  assert.equal(events.filter((e) => e.startsWith("sleep")).length, TARBALL_WAIT_MS / 15_000);
});

test("release.ts reuses a version already on the store instead of failing", () => {
  const root = path.resolve(import.meta.dirname, "..");
  const version = (JSON.parse(fs.readFileSync(path.join(root, "packages", "testingterm", "package.json"), "utf8")) as { version: string }).version;
  const store = fs.mkdtempSync(path.join(os.tmpdir(), "release-store-"));
  const body = Buffer.from(`app tarball ${Date.now()}`);
  const file = `builds/${version}/abc/testingterm-${version}-linux-x64.tar.gz`;
  fs.mkdirSync(path.dirname(path.join(store, file)), { recursive: true });
  fs.writeFileSync(path.join(store, file), body);
  const record = { version, targets: { "linux-x64": { app: { file, sha256: createHash("sha256").update(body).digest("hex"), size: body.length } } } };
  fs.mkdirSync(path.join(store, "v1", "builds"), { recursive: true });
  fs.writeFileSync(path.join(store, "v1", "builds", `${version}.json`), JSON.stringify(record));

  const packed = path.join(root, "out", "pack", path.basename(file));
  const local = fs.existsSync(packed) ? fs.readFileSync(packed) : null;
  try {
    const result = spawnSync(process.execPath, [path.join(root, "scripts", "release.ts"), "--to", store, "--no-build"], { encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, /already on/);
    assert.deepEqual(fs.readFileSync(packed), body);
    assert.deepEqual(fs.readdirSync(path.join(store, "v1")), ["builds"]);
  } finally {
    if (local) fs.writeFileSync(packed, local);
    else fs.rmSync(packed, { force: true });
    fs.rmSync(store, { recursive: true, force: true });
  }
});

function clock() {
  const events: string[] = [];
  const deps: RetryDeps = {
    async sleep(ms) {
      events.push(`sleep ${ms}`);
    },
    log() {},
  };
  return { deps, events };
}

function fakeR2(script: Array<number | Error>) {
  const { deps, events } = clock();
  const objects = new Map<string, Uint8Array>();
  const send: Send = async (method, key, body) => {
    events.push(`${method} ${key}`);
    const next = script.shift() ?? 200;
    if (next instanceof Error) throw next;
    if (next !== 200) return new Response(`<Error>${next}</Error>`, { status: next });
    if (method === "PUT") objects.set(key, body!);
    const stored = objects.get(key);
    if (method !== "PUT" && !stored) return new Response(null, { status: 404 });
    return new Response(method === "GET" ? (stored as BodyInit) : null, { status: 200 });
  };
  return { store: r2Store(deps, send), events, objects };
}

const OPTIONS = { contentType: "application/json", cacheControl: "no-cache" };

test("an R2 PUT that gets a 5xx or a dropped connection is retried with backoff", async () => {
  const reset = new TypeError("fetch failed", { cause: Object.assign(new Error("other side closed"), { code: "UND_ERR_SOCKET" }) });
  const { store, events, objects } = fakeR2([503, reset]);
  await store.put("v1/stable/latest.json", new Uint8Array([1]), OPTIONS);
  assert.deepEqual(events, ["PUT v1/stable/latest.json", `sleep ${RETRY_DELAYS_MS[0]}`, "PUT v1/stable/latest.json", `sleep ${RETRY_DELAYS_MS[1]}`, "PUT v1/stable/latest.json"]);
  assert.deepEqual(objects.get("v1/stable/latest.json"), new Uint8Array([1]));
});

test("an R2 GET that gets a 5xx is retried instead of failing", async () => {
  const { store, events } = fakeR2([200, 502]);
  await store.put("a", new Uint8Array([7]), OPTIONS);
  assert.deepEqual(await store.get("a"), new Uint8Array([7]));
  assert.deepEqual(events, ["PUT a", "GET a", `sleep ${RETRY_DELAYS_MS[0]}`, "GET a"]);
  assert.equal(await store.get("missing"), null);
});

test("an R2 error that is not transient fails at once", async () => {
  const { store, events } = fakeR2([403]);
  await assert.rejects(store.put("a", new Uint8Array([1]), OPTIONS), /PUT a: 403/);
  assert.deepEqual(events, ["PUT a"]);
});

test("R2 retries stop after the last backoff step", async () => {
  const { store, events } = fakeR2(Array.from({ length: 20 }, () => 503));
  await assert.rejects(store.put("a", new Uint8Array([1]), OPTIONS), new RegExp(`after ${RETRY_DELAYS_MS.length + 1} attempts`));
  assert.equal(events.filter((e) => e === "PUT a").length, RETRY_DELAYS_MS.length + 1);
});

const BAD_GATEWAY: GhResult = { code: 1, stdout: "", stderr: "HTTP 502: Bad Gateway (https://api.github.com/repos/zenbu-labs/testingterm/releases/tags/v1.2.3)\n" };
const NOT_FOUND: GhResult = { code: 1, stdout: "", stderr: "release not found\n" };
const ok = (stdout = ""): GhResult => ({ code: 0, stdout, stderr: "" });
const view = (isDraft: boolean, assets: string[] = []) => ok(JSON.stringify({ isDraft, assets: assets.map((name) => ({ name, state: "uploaded" })) }));

function fakeGh(script: GhResult[]) {
  const { deps, events } = clock();
  const gh = async (args: string[]) => {
    events.push(`gh ${args.slice(0, 2).join(" ")}`);
    return script.shift() ?? ok();
  };
  return { deps: { ...deps, gh }, events };
}

test("a gh release view that fails with a 5xx is retried instead of falling through to create", async () => {
  const { deps, events } = fakeGh([BAD_GATEWAY, view(true)]);
  assert.equal(await publishRelease("v1.2.3", ["app.tar.gz"], deps), "published-draft");
  assert.deepEqual(events, ["gh release view", `sleep ${RETRY_DELAYS_MS[0]}`, "gh release view", "gh release upload", "gh release edit"]);
});

test("a gh release create that fails with a 5xx after the release landed is not created twice", async () => {
  const { deps, events } = fakeGh([NOT_FOUND, BAD_GATEWAY, view(false, ["app.tar.gz"])]);
  assert.equal(await publishRelease("v1.2.3", ["app.tar.gz"], deps), "already-published");
  assert.deepEqual(events, ["gh release view", "gh release create", `sleep ${RETRY_DELAYS_MS[0]}`, "gh release view"]);
});

test("a gh call whose connection drops is retried", async () => {
  const dropped: GhResult = { code: 1, stdout: "", stderr: 'Post "https://api.github.com/graphql": EOF\n' };
  const refused: GhResult = { code: 1, stdout: "", stderr: 'Post "https://uploads.github.com/repos/zenbu-labs/testingterm/releases/1/assets": dial tcp 140.82.112.6:443: connect: connection refused\n' };
  const { deps, events } = fakeGh([dropped, NOT_FOUND, refused, view(true)]);
  assert.equal(await publishRelease("v1.2.3", ["app.tar.gz"], deps), "published-draft");
  assert.deepEqual(events, ["gh release view", `sleep ${RETRY_DELAYS_MS[0]}`, "gh release view", "gh release create", `sleep ${RETRY_DELAYS_MS[1]}`, "gh release view", "gh release upload", "gh release edit"]);
});

test("a missing release is created and a published one is left alone", async () => {
  const created = fakeGh([NOT_FOUND, ok()]);
  assert.equal(await publishRelease("v1.2.3", ["app.tar.gz"], created.deps), "created");
  assert.deepEqual(created.events, ["gh release view", "gh release create"]);
  const published = fakeGh([view(false, ["app.tar.gz"])]);
  assert.equal(await publishRelease("v1.2.3", ["app.tar.gz"], published.deps), "already-published");
  assert.deepEqual(published.events, ["gh release view"]);
});

test("a published release missing an asset, or with one half uploaded, gets it uploaded", async () => {
  const partial = ok(JSON.stringify({ isDraft: false, assets: [{ name: "a.tar.gz", state: "uploaded" }, { name: "b.tar.gz", state: "starter" }] }));
  const uploads: string[][] = [];
  const { deps, events } = fakeGh([partial]);
  const gh = deps.gh;
  deps.gh = async (args) => (args[1] === "upload" && uploads.push(args), gh(args));
  assert.equal(await publishRelease("v1.2.3", ["out/pack/a.tar.gz", "out/pack/b.tar.gz", "out/pack/c.tar.gz"], deps), "already-published");
  assert.deepEqual(events, ["gh release view", "gh release upload"]);
  assert.deepEqual(uploads, [["release", "upload", "v1.2.3", "out/pack/b.tar.gz", "out/pack/c.tar.gz", "--clobber"]]);
});

test("a gh failure that is not transient fails at once", async () => {
  const { deps, events } = fakeGh([{ code: 1, stdout: "", stderr: "HTTP 403: Resource not accessible by integration\n" }]);
  await assert.rejects(publishRelease("v1.2.3", ["app.tar.gz"], deps), /gh release view failed \(exit 1\): HTTP 403/);
  assert.deepEqual(events, ["gh release view"]);
});
