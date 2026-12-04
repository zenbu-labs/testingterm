import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const zon = fs.readFileSync(path.join(ROOT, "engine", "vendor", "libghostty-vt", "build.zig.zon"), "utf8");
const url = /https:\/\/deps\.files\.ghostty\.org\/ghostty-themes[^"]+/.exec(zon)?.[0];
if (!url) throw new Error("no ghostty-themes url in build.zig.zon");

const work = fs.mkdtempSync(path.join(os.tmpdir(), "ghostty-themes-"));
execFileSync("curl", ["-fsSL", url, "-o", path.join(work, "themes.tgz")]);
execFileSync("tar", ["-xzf", path.join(work, "themes.tgz"), "-C", work]);
const dir = path.join(work, "ghostty");

const hex = (value: string | undefined) => (value ?? "").trim().replace(/^#/, "").toLowerCase();
const rows: string[] = [];
const names: string[] = [];
for (const name of fs.readdirSync(dir).sort((a, b) => a.localeCompare(b))) {
  const palette: string[] = Array(16).fill("");
  const values: Record<string, string> = {};
  for (const line of fs.readFileSync(path.join(dir, name), "utf8").split("\n")) {
    const match = /^\s*([a-z-]+)\s*=\s*(.+?)\s*$/.exec(line);
    if (!match) continue;
    if (match[1] === "palette") {
      const [index, color] = match[2].split("=");
      if (Number(index) < 16) palette[Number(index)] = hex(color);
    } else {
      values[match[1]] = match[2];
    }
  }
  if (!values.background || !values.foreground) continue;
  rows.push([name, hex(values.background), hex(values.foreground), hex(values["cursor-color"]), hex(values["cursor-text"]), palette.join(",")].join("\t"));
  names.push(name);
}

fs.mkdirSync(path.join(ROOT, "engine", "themes"), { recursive: true });
fs.writeFileSync(path.join(ROOT, "engine", "themes", "ghostty.tsv"), `${rows.join("\n")}\n`);
fs.writeFileSync(
  path.join(ROOT, "packages", "testingterm", "src", "themes.gen.ts"),
  `export const GHOSTTY_THEMES = ${JSON.stringify(names, null, 2)} as const;\n\nexport type GhosttyTheme = (typeof GHOSTTY_THEMES)[number];\n`,
);
fs.rmSync(work, { recursive: true, force: true });
process.stderr.write(`wrote ${rows.length} themes\n`);
