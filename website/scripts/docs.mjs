import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..", "docs");
const CURRENT = path.join(ROOT, "current");
const REPO_PATH = "website/docs/current";
const readJson = (file) => JSON.parse(fs.readFileSync(file, "utf8"));
const versionsFile = path.join(ROOT, "versions.json");

function folder(version, latest) {
  return path.join(ROOT, version === latest ? "current" : version);
}

function resolve(version, name, { latest, versions }) {
  const chain = versions.slice(0, versions.indexOf(version) + 1).reverse();
  for (const v of chain) {
    const dir = folder(v, latest);
    const removedFile = path.join(dir, "removed.json");
    if (v !== latest && fs.existsSync(removedFile) && readJson(removedFile).includes(name)) return null;
    if (fs.existsSync(path.join(dir, name))) return path.join(dir, name);
  }
  return null;
}

function check() {
  const config = readJson(versionsFile);
  const problems = [];
  for (const version of config.versions) {
    const navFile = resolve(version, "nav.json", config);
    if (!navFile) {
      problems.push(`${version}: no nav.json`);
      continue;
    }
    const slugs = readJson(navFile).flatMap((section) => section.pages.map((p) => p.slug));
    for (const slug of slugs) {
      const file = resolve(version, `${slug}.md`, config);
      if (!file) {
        problems.push(`${version}: ${slug}.md is in the sidebar but missing`);
        continue;
      }
      const text = fs.readFileSync(file, "utf8");
      for (const [, target] of text.matchAll(/\]\(([^)#\s]+)(#[^)]*)?\)/g)) {
        if (/^https?:/.test(target)) continue;
        if (!slugs.includes(target.replace(/\.md$/, ""))) problems.push(`${version}/${slug}: link to missing page "${target}"`);
      }
    }
  }
  if (problems.length) {
    console.error(problems.join("\n"));
    process.exit(1);
  }
  console.log(`docs ok: ${config.versions.join(", ")}`);
}

function release(next, from) {
  const config = readJson(versionsFile);
  if (config.versions.includes(next)) throw new Error(`${next} is already a docs version`);
  const previous = config.latest;
  const tag = from ?? `v${previous}`;
  const listed = execFileSync("git", ["ls-tree", "-r", "--name-only", tag, `${REPO_PATH}/`], { encoding: "utf8" }).trim();
  if (!listed) throw new Error(`${tag} has no ${REPO_PATH}; pass --from <git ref> with the docs as they were for ${previous}`);
  const before = new Map(listed.split("\n").map((file) => [path.relative(REPO_PATH, file), execFileSync("git", ["show", `${tag}:${file}`])]));
  const now = new Set(fs.readdirSync(CURRENT));
  const frozen = path.join(ROOT, previous);
  fs.mkdirSync(frozen, { recursive: true });
  let changed = 0;
  for (const [name, content] of before) {
    const current = path.join(CURRENT, name);
    if (fs.existsSync(path.join(frozen, name))) continue;
    if (!fs.existsSync(current) || !fs.readFileSync(current).equals(content)) {
      fs.writeFileSync(path.join(frozen, name), content);
      changed++;
    }
  }
  const added = [...now].filter((name) => !before.has(name));
  if (added.length) fs.writeFileSync(path.join(frozen, "removed.json"), `${JSON.stringify(added.sort(), null, 2)}\n`);
  fs.writeFileSync(versionsFile, `${JSON.stringify({ latest: next, versions: [next, ...config.versions] }, null, 2)}\n`);
  console.log(`froze ${previous}: ${changed} changed pages kept, ${added.length} pages marked as not in ${previous}; latest is now ${next}`);
}

const [command, argument, ...rest] = process.argv.slice(2);
const fromAt = rest.indexOf("--from");
if (command === "check") check();
else if (command === "release" && argument) release(argument, fromAt === -1 ? undefined : rest[fromAt + 1]);
else {
  console.error("usage: node scripts/docs.mjs check\n       node scripts/docs.mjs release <new version> [--from <git ref>]");
  process.exit(2);
}
