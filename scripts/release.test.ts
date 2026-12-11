import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";

import { classify, publishAll, publishWithRetry, RETRY_DELAYS_MS, TARBALL_WAIT_MS, type Package, type PublishDeps } from "./npm-publish.ts";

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
