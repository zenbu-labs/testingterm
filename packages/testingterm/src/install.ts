import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { PACKAGE_ROOT } from "./paths.ts";

function dataBase(): string {
  const configured = process.env.XDG_DATA_HOME;
  return configured && path.isAbsolute(configured) ? configured : path.join(os.homedir(), ".local", "share");
}

export const DATA_DIR = process.env.TESTINGTERM_DATA_DIR ?? path.join(dataBase(), "testingterm");
export const RELEASES_URL = (process.env.TESTINGTERM_RELEASES ?? "https://testingterm.com/install").replace(/\/$/, "");
export const CHANNEL = process.env.TESTINGTERM_CHANNEL ?? "stable";
export const TARGET = `${process.platform}-${process.arch}`;

export const installPaths = {
  builds: path.join(DATA_DIR, "builds"),
  runtimes: path.join(DATA_DIR, "runtimes"),
  current: path.join(DATA_DIR, "current"),
  previous: path.join(DATA_DIR, "previous"),
  skill: path.join(DATA_DIR, "skill"),
  downloads: path.join(DATA_DIR, "downloads"),
};

export function installed(): boolean {
  const real = (file: string) => {
    try {
      return fs.realpathSync(file);
    } catch {
      return null;
    }
  };
  const builds = real(installPaths.builds);
  const own = real(PACKAGE_ROOT);
  return Boolean(builds && own && own.startsWith(builds + path.sep));
}
