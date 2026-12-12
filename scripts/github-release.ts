import { spawn } from "node:child_process";
import path from "node:path";
import { parseArgs } from "node:util";

import { realRetryDeps, retry, type RetryDeps } from "./retry.ts";

export interface GhResult {
  code: number;
  stdout: string;
  stderr: string;
}

export interface GithubDeps extends RetryDeps {
  gh(args: string[]): Promise<GhResult>;
}

function failed(args: string[], result: GhResult): Error {
  // fixme: placeholder copy
  return new Error(`gh ${args.slice(0, 2).join(" ")} failed (exit ${result.code}): ${(result.stderr || result.stdout).trim()}`);
}

async function gh(deps: GithubDeps, args: string[]): Promise<GhResult> {
  const result = await deps.gh(args);
  if (result.code !== 0) throw failed(args, result);
  return result;
}

type ReleaseState = { state: "missing" } | { state: "draft" | "published"; assets: string[] };

async function releaseState(tag: string, deps: GithubDeps): Promise<ReleaseState> {
  const args = ["release", "view", tag, "--json", "isDraft,assets"];
  const result = await deps.gh(args);
  if (result.code !== 0) {
    if (/^release not found$|^HTTP 404\b/im.test(result.stderr)) return { state: "missing" };
    throw failed(args, result);
  }
  const view = JSON.parse(result.stdout) as { isDraft: boolean; assets: Array<{ name: string; state: string }> };
  return { state: view.isDraft ? "draft" : "published", assets: view.assets.filter((asset) => asset.state === "uploaded").map((asset) => asset.name) };
}

export function publishRelease(tag: string, assets: string[], deps: GithubDeps): Promise<"created" | "published-draft" | "already-published"> {
  return retry(
    `GitHub release ${tag}`,
    async () => {
      const release = await releaseState(tag, deps);
      if (release.state === "published") {
        const missing = assets.filter((file) => !release.assets.includes(path.basename(file)));
        if (missing.length) await gh(deps, ["release", "upload", tag, ...missing, "--clobber"]);
        deps.log(`release ${tag} is already published${missing.length ? `; uploaded ${missing.map((file) => path.basename(file)).join(", ")}` : ""}`);
        return "already-published";
      }
      if (release.state === "draft") {
        await gh(deps, ["release", "upload", tag, ...assets, "--clobber"]);
        await gh(deps, ["release", "edit", tag, "--draft=false"]);
        deps.log(`published the draft release ${tag}`);
        return "published-draft";
      }
      const { stdout } = await gh(deps, ["release", "create", tag, ...assets, "--title", tag, "--generate-notes", "--verify-tag"]);
      deps.log(`created release ${tag}: ${stdout.trim()}`);
      return "created";
    },
    deps,
  );
}

function runGh(args: string[]): Promise<GhResult> {
  return new Promise((resolve) => {
    const child = spawn("gh", args, { stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk: Buffer) => (stdout += chunk));
    child.stderr.on("data", (chunk: Buffer) => (stderr += chunk));
    child.on("error", (error) => resolve({ code: 1, stdout, stderr: `${stderr}${error.message}` }));
    child.on("close", (code) => resolve({ code: code ?? 1, stdout, stderr }));
  });
}

if (import.meta.main) {
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { "delay-scale": { type: "string", default: "1" } } });
  const [tag, ...assets] = positionals;
  try {
    // fixme: placeholder copy
    if (!tag || assets.length === 0) throw new Error("usage: github-release.ts <tag> <asset>...");
    await publishRelease(tag, assets, { ...realRetryDeps("github-release", Number(values["delay-scale"])), gh: runGh });
  } catch (error) {
    process.stderr.write(`github-release: ${(error as Error).message}\n`);
    process.exit(1);
  }
}
