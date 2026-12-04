import { normalizeLaunch } from "./runner.ts";
import { Terminal } from "./terminal.ts";
import type { LaunchOptions } from "./types.ts";

export { Terminal } from "./terminal.ts";
export { Locator, LocatorError } from "./locator.ts";
export type { TextQuery } from "./locator.ts";
export { expect, AssertionError } from "./expect.ts";
export type { TerminalAssertions, LocatorAssertions, ValueAssertions } from "./expect.ts";
export { test } from "./runner.ts";
export type { TestContext, TestOptions, TestFunction, TestResult, RunResult } from "./runner.ts";
export { EngineError } from "./errors.ts";
export type * from "./types.ts";
// fixme: placeholder copy
/** Every Ghostty theme name you can pass as `theme`, besides "dark" and "light". */
export { CAPABILITY_PRESETS as capabilityPresets } from "./capabilities.ts";
export { GHOSTTY_THEMES as ghosttyThemes, REX_THEMES as rexThemes } from "./themes.gen.ts";

// fixme: placeholder copy
/**
 * Start a program in a new terminal.
 *
 * ```js
 * const term = launch("htop");
 * await term.waitForText("Load average");
 * await term.screenshot();
 * ```
 *
 * A string runs through `sh -c`; an array runs the program directly. The terminal closes
 * on its own when the script or test ends, or call `close()`.
 */
export function launch(command?: string | string[] | LaunchOptions, options?: LaunchOptions): Terminal {
  return Terminal.launch(normalizeLaunch(command, options));
}
