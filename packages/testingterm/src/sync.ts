import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import type { Theme, ThemeColors } from "./types.ts";

export interface Synced {
  theme: Theme;
  fontSize?: number;
}

function appearance(): "light" | "dark" {
  if (process.platform !== "darwin") return "dark";
  try {
    return execFileSync("defaults", ["read", "-g", "AppleInterfaceStyle"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim() === "Dark" ? "dark" : "light";
  } catch {
    return "light";
  }
}

function ghosttyDirs(): string[] {
  const override = process.env.TESTINGTERM_GHOSTTY_CONFIG_DIRS;
  if (override) return override.split(path.delimiter).filter(Boolean);
  const xdg = process.env.XDG_CONFIG_HOME && path.isAbsolute(process.env.XDG_CONFIG_HOME) ? process.env.XDG_CONFIG_HOME : path.join(os.homedir(), ".config");
  const dirs = [path.join(xdg, "ghostty")];
  if (process.platform === "darwin") dirs.push(path.join(os.homedir(), "Library", "Application Support", "com.mitchellh.ghostty"));
  return dirs;
}

function unquote(value: string): string {
  const v = value.trim();
  return v.length >= 2 && v.startsWith('"') && v.endsWith('"') ? v.slice(1, -1) : v;
}

function readGhostty(file: string, values: Map<string, string[]>, seen: Set<string>) {
  const real = path.resolve(file);
  if (seen.has(real)) return;
  seen.add(real);
  let text: string;
  try {
    text = fs.readFileSync(real, "utf8");
  } catch {
    return;
  }
  for (const line of text.split("\n")) {
    const match = /^\s*([a-z0-9-]+)\s*=\s*(.*?)\s*$/.exec(line);
    if (!match) continue;
    const [, key, raw] = match;
    const value = unquote(raw);
    if (key === "config-file") {
      const target = value.replace(/^\?/, "");
      const expanded = target.startsWith("~/") ? path.join(os.homedir(), target.slice(2)) : target;
      readGhostty(path.isAbsolute(expanded) ? expanded : path.join(path.dirname(real), expanded), values, seen);
      continue;
    }
    if (key === "palette") values.set("palette", [...(values.get("palette") ?? []), value]);
    else values.set(key, [value]);
  }
}

function pick(theme: string, mode: "light" | "dark" | undefined): string {
  if (!theme.includes(":") || !/(^|,)\s*(light|dark)\s*:/.test(theme)) return theme;
  const pairs = Object.fromEntries(theme.split(",").map((part) => part.split(":").map((s) => s.trim()) as [string, string]));
  return pairs[mode ?? appearance()] ?? pairs.dark ?? pairs.light ?? theme;
}

function ghosttyThemeFile(name: string): string | null {
  if (path.isAbsolute(name)) return fs.existsSync(name) ? name : null;
  for (const dir of ghosttyDirs()) {
    const file = path.join(dir, "themes", name);
    if (fs.existsSync(file)) return file;
  }
  return null;
}

function colorsFrom(values: Map<string, string[]>): ThemeColors {
  const colors: ThemeColors = {};
  const one = (key: string) => values.get(key)?.at(-1);
  const hex = (value: string | undefined) => (value && /^#?[0-9a-f]{6}$/i.test(value) ? `#${value.replace(/^#/, "")}` : undefined);
  colors.background = hex(one("background"));
  colors.foreground = hex(one("foreground"));
  colors.cursor = hex(one("cursor-color"));
  colors.cursorText = hex(one("cursor-text"));
  const palette: Record<number, string> = {};
  for (const entry of values.get("palette") ?? []) {
    const [index, color] = entry.split("=");
    const value = hex(color?.trim());
    if (value && Number(index) >= 0 && Number(index) < 256) palette[Number(index)] = value;
  }
  if (Object.keys(palette).length) colors.palette = palette;
  for (const key of Object.keys(colors) as (keyof ThemeColors)[]) if (colors[key] === undefined) delete colors[key];
  return colors;
}

export function ghostty(mode?: "light" | "dark"): Synced {
  const values = new Map<string, string[]>();
  const seen = new Set<string>();
  for (const dir of ghosttyDirs()) {
    for (const name of ["config", "config.ghostty"]) readGhostty(path.join(dir, name), values, seen);
  }
  // fixme: placeholder copy
  if (seen.size === 0 || values.size === 0) throw new Error(`no Ghostty config found (looked in ${ghosttyDirs().join(", ")})`);
  const own = colorsFrom(values);
  const themeName = values.get("theme")?.at(-1);
  let base: ThemeColors = {};
  let baseName: string | undefined;
  if (themeName) {
    const chosen = pick(themeName, mode);
    const file = ghosttyThemeFile(chosen);
    if (file) {
      const themeValues = new Map<string, string[]>();
      readGhostty(file, themeValues, new Set());
      base = colorsFrom(themeValues);
    } else {
      baseName = chosen;
    }
  }
  const palette = { ...(base.palette as Record<number, string> | undefined), ...(own.palette as Record<number, string> | undefined) };
  const theme: ThemeColors = { ...(baseName ? { base: baseName } : {}), ...base, ...own, ...(Object.keys(palette).length ? { palette } : {}) };
  const size = Number(values.get("font-size")?.at(-1));
  return { theme, fontSize: Number.isFinite(size) && size > 0 ? size : undefined };
}

function rexDefault(key: string): string | null {
  try {
    return execFileSync("defaults", ["read", "com.superlogical.rex", key], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
}

export function rex(mode?: "light" | "dark"): Synced {
  // fixme: placeholder copy
  if (process.platform !== "darwin") throw new Error("Rex settings are only on macOS");
  const which = mode ?? appearance();
  const id = rexDefault(which === "dark" ? "Workspace.darkThemeID" : "Workspace.lightThemeID") ?? (which === "dark" ? "merino-dark" : "merino-light");
  const custom = rexDefault("Workspace.customThemes");
  if (custom) {
    try {
      const themes = JSON.parse(custom) as Array<{ id: string; source?: { background?: string; foreground?: string; cursor?: string; cursorText?: string; ansi?: string[] } }>;
      const found = themes.find((theme) => theme.id === id)?.source;
      if (found) return { theme: { background: found.background, foreground: found.foreground, cursor: found.cursor, cursorText: found.cursorText, palette: found.ansi } };
    } catch {}
  }
  return { theme: `rex:${id}` };
}

export function syncTheme(theme: Theme | undefined): Synced | null {
  if (typeof theme !== "string") return null;
  const match = /^(ghostty|rex)(?::(light|dark))?$/i.exec(theme.trim());
  if (!match) return null;
  const mode = match[2]?.toLowerCase() as "light" | "dark" | undefined;
  return match[1].toLowerCase() === "ghostty" ? ghostty(mode) : rex(mode);
}
