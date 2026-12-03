import fs from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";

const ROOT = path.resolve(import.meta.dirname, "..");
const PACKAGE = path.join(ROOT, "packages", "testingterm");
const TARGETS = ["darwin-arm64", "darwin-x64", "linux-x64", "linux-arm64"];
const ENGINES = ["testingterm-engine", "testingterm-engine-headed"];

const { values } = parseArgs({
  options: {
    engines: { type: "string" },
    out: { type: "string", default: path.join(ROOT, "out", "npm") },
    targets: { type: "string" },
  },
});

const manifest = JSON.parse(fs.readFileSync(path.join(PACKAGE, "package.json"), "utf8")) as Record<string, unknown> & { version: string };
const version = manifest.version;
const out = path.resolve(values.out!);
fs.rmSync(out, { recursive: true, force: true });

function enginesFor(target: string): string | null {
  const dirs = values.engines ? [path.join(values.engines, target)] : `${process.platform}-${process.arch}` === target ? [path.join(ROOT, "engine", "target", "release")] : [];
  return dirs.find((dir) => ENGINES.every((name) => fs.existsSync(path.join(dir, name)))) ?? null;
}

const wanted = values.targets?.split(",") ?? TARGETS;
const built: string[] = [];
for (const target of wanted) {
  const engines = enginesFor(target);
  if (!engines) {
    if (values.targets) throw new Error(`no engine binaries for ${target}`);
    continue;
  }
  const [os, cpu] = target.split("-");
  const dir = path.join(out, target);
  fs.mkdirSync(path.join(dir, "bin"), { recursive: true });
  for (const name of ENGINES) {
    fs.copyFileSync(path.join(engines, name), path.join(dir, "bin", name));
    fs.chmodSync(path.join(dir, "bin", name), 0o755);
  }
  fs.copyFileSync(path.join(ROOT, "LICENSE"), path.join(dir, "LICENSE"));
  fs.writeFileSync(
    path.join(dir, "package.json"),
    `${JSON.stringify(
      {
        name: `@zenbu-labs/testingterm-${target}`,
        version,
        // fixme: placeholder copy
        description: `The testingterm terminal engine for ${target}`,
        license: "MIT",
        repository: manifest.repository,
        homepage: manifest.homepage,
        os: [os],
        cpu: [cpu],
        files: ["bin"],
        preferUnplugged: true,
      },
      null,
      2,
    )}\n`,
  );
  built.push(target);
}

const main = path.join(out, "testingterm");
fs.mkdirSync(main, { recursive: true });
for (const entry of ["dist", "skill"]) {
  // fixme: placeholder copy
  if (!fs.existsSync(path.join(PACKAGE, entry))) throw new Error(`packages/testingterm/${entry} is missing; run pnpm --filter testingterm build first`);
  fs.cpSync(path.join(PACKAGE, entry), path.join(main, entry), { recursive: true });
}
fs.copyFileSync(path.join(ROOT, "LICENSE"), path.join(main, "LICENSE"));
if (fs.existsSync(path.join(PACKAGE, "AGENT-DOCS.md"))) fs.copyFileSync(path.join(PACKAGE, "AGENT-DOCS.md"), path.join(main, "AGENT-DOCS.md"));
const published: Record<string, unknown> = { ...manifest };
delete published.devDependencies;
delete published.scripts;
published.optionalDependencies = Object.fromEntries(TARGETS.map((target) => [`@zenbu-labs/testingterm-${target}`, version]));
fs.writeFileSync(path.join(main, "package.json"), `${JSON.stringify(published, null, 2)}\n`);

process.stdout.write(`${[...built, "testingterm"].map((name) => path.join(out, name)).join("\n")}\n`);
