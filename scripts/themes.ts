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

const REX_APP = "/Applications/Rex.app/Contents/Resources/SuperUI_SuperDesignTokens.bundle/Contents/Resources/themes.json";
const rexSource = process.argv.includes("--rex") ? process.argv[process.argv.indexOf("--rex") + 1] : REX_APP;
const rexTable = path.join(ROOT, "engine", "themes", "rex.tsv");
interface P3 {
  red: number;
  green: number;
  blue: number;
}
interface RexTheme {
  id: string;
  name: string;
  source: { background: string; foreground: string; cursor?: string; cursorText?: string; ansi: string[] };
  palette: P3[];
  cssVariables: Record<string, string>;
}
const encode = (v: number) => {
  const c = Math.min(1, Math.max(0, v));
  return c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;
};
const decode = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const p3ToHex = ({ red, green, blue }: P3) => {
  const [r, g, b] = [decode(red), decode(green), decode(blue)];
  const srgb = [1.2249401 * r - 0.2249404 * g, -0.0420569 * r + 1.0420571 * g, -0.0196376 * r - 0.0786361 * g + 1.0982735 * b];
  return srgb.map((c) => Math.round(encode(c) * 255).toString(16).padStart(2, "0")).join("");
};
let rexNames: string[] = [];
if (fs.existsSync(rexSource)) {
  const themes = JSON.parse(fs.readFileSync(rexSource, "utf8")) as RexTheme[];
  const lines = themes.map((theme) => {
    const term = theme.cssVariables["--super-term-bg"]?.split(/\s+/).map((n) => Number(n).toString(16).padStart(2, "0")).join("");
    const palette = theme.palette.map((color, i) => (i < 16 && theme.source.ansi[i] ? hex(theme.source.ansi[i]) : p3ToHex(color)));
    return [theme.name, term ?? hex(theme.source.background), hex(theme.source.foreground), hex(theme.source.cursor), hex(theme.source.cursorText), palette.join(","), theme.id].join("\t");
  });
  fs.writeFileSync(rexTable, `${lines.join("\n")}\n`);
  process.stderr.write(`wrote ${lines.length} Rex themes from ${rexSource}\n`);
}
if (fs.existsSync(rexTable)) rexNames = fs.readFileSync(rexTable, "utf8").trim().split("\n").map((line) => line.split("\t")[0]);
fs.writeFileSync(
  path.join(ROOT, "packages", "testingterm", "src", "themes.gen.ts"),
  `export const GHOSTTY_THEMES = ${JSON.stringify(names, null, 2)} as const;\n\nexport type GhosttyTheme = (typeof GHOSTTY_THEMES)[number];\n\nexport const REX_THEMES = ${JSON.stringify(rexNames, null, 2)} as const;\n\nexport type RexTheme = (typeof REX_THEMES)[number];\n`,
);
fs.rmSync(work, { recursive: true, force: true });
process.stderr.write(`wrote ${rows.length} themes\n`);
