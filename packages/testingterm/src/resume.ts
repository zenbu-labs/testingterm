import fs from "node:fs";

import type { ResumeRecord, ResumeReport } from "./types.ts";

export interface ResumeState {
  record: ResumeRecord | null;
  reports: ResumeReport[];
}

export function lastReport(reports: ResumeReport[]): string {
  const last = reports.at(-1);
  // fixme: placeholder copy
  return last ? `the last report was ${last.verdict}${last.reason ? `: ${last.reason}` : ""}` : "the program never reported one";
}

// The command and directory to resume in, or an error saying why not: no record, or a working directory that is gone.
export function resumeTarget(state: ResumeState, launchCwd: string, explicitCwd?: string): { argv: string[]; cwd: string } {
  const { record, reports } = state;
  // fixme: placeholder copy
  if (!record) throw new Error(`no resume record: ${lastReport(reports)}`);
  const reported = reports.findLast((report) => report.verdict === "accepted")?.cwd !== undefined;
  let cwd = explicitCwd ?? record.cwd ?? launchCwd;
  if (!fs.existsSync(cwd) && explicitCwd === undefined && record.cwd !== null) {
    // fixme: placeholder copy
    if (reported) throw new Error(`not resuming: the reported working directory ${cwd} no longer exists`);
    cwd = launchCwd;
  }
  // fixme: placeholder copy
  if (!fs.existsSync(cwd)) throw new Error(`not resuming: the working directory ${cwd} does not exist`);
  return { argv: record.argv, cwd };
}
