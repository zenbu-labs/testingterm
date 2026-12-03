<!-- fixme: placeholder copy -->
# testingterm: documentation for agents

Paths are relative to `packages/testingterm/`. Public exports: `src/index.ts`. Every public method has a doc comment in its `.d.ts`.

## Where things are

| path | contents |
| --- | --- |
| `src/index.ts` | `launch`, and re-exports of everything public |
| `src/terminal.ts` | `Terminal`: input, waits, screen reads, screenshots, recording, profiling, `verify` |
| `src/locator.ts` | `Locator` from `terminal.getByText()`: strict text matching, `click`, `hover`, `nth` |
| `src/expect.ts` | `expect()`: retrying assertions for terminals and locators, plain checks for values |
| `src/runner.ts` | `test()`, and how `testingterm run` loads files, retries, and collects artifacts |
| `src/types.ts` | `LaunchOptions`, `Screen`, `Box`, `VerifyOptions` and the other public types |
| `src/ai.ts` | experimental `verify`: runs Claude Code or Codex over ACP against a terminal |
| `src/engine.ts` | the JSON-lines protocol to the Rust engine (stdio for scripts, a unix socket for the CLI) |
| `src/cli/` | the `testingterm` CLI; `help.ts` holds every command's help text |
| `../../engine/crates/core/src/engine.rs` | the engine: requests, waits, input queue, screenshots, recording, profiles |
| `../../engine/crates/core/src/raster.rs` | the CPU renderer used for screenshots, videos and the headed window |
| `../../skill/testingterm/SKILL.md` | the skill `testingterm setup` installs for coding agents |

## The model

`launch()` starts the engine (one process per terminal) and returns a `Terminal` right away; requests queue until the engine is up. The engine runs the program in a pty, feeds its output to libghostty-vt, and answers requests. Waits run inside the engine and resolve the moment their condition holds, so nothing polls. Input is queued with a few milliseconds between keys (60ms after a lone Escape) so programs read one key at a time, the way they would from a person.

Coordinates for mouse actions are pixels in screenshot space (padding included, scaled by `scale`), or cells with `{ col, row }`. `find()` and `getByText().box()` return both.

Every terminal also listens on a unix socket and is listed by `testingterm ls`, so the CLI and agents can inspect a terminal a running script opened.

## Library API

```ts
launch(command?: string | string[] | LaunchOptions, options?: LaunchOptions): Terminal

terminal.screen() / text() / scrollback() / styles() / info()
terminal.type(text, { delay }) / press(keys, { count }) / paste(text)
terminal.click(point, { button, count, modifiers }) / dblclick / move / down / up / drag(from, to) / wheel(lines, at?)
terminal.getByText(text | RegExp, { exact }) -> Locator: first() last() nth(i) all() count() box() waitFor() click() hover()
terminal.find(text | RegExp) -> Box[]
terminal.waitForText / waitForGone / waitForIdle(ms) / waitForStable(ms) / waitForTitle / waitForExit
terminal.screenshot({ path, name, cursor }) -> { path, width, height }
terminal.startRecording({ path, fps }) / stopRecording()
terminal.startProfile({ path }) / stopProfile()
terminal.resize(cols, rows) / signal(name) / focus(bool) / scroll(lines)
terminal.verify(statement, { agent, model, effort, interact, timeout, artifacts, soft })   experimental
terminal.close() -> { video?, profile? }

expect(terminal).toHaveText / toHaveScreen / toHaveTitle / toHaveCursorAt / toHaveExited({ code })   (.not works)
expect(locator).toBeVisible / toHaveCount
expect(value).toBe / toEqual / toBeTruthy / toContain / toMatch / toBeGreaterThan / toBeLessThan

test(name, async ({ launch, name, artifacts }) => {}, { timeout, retries })   test.only  test.skip
```

## Environment variables

| name | effect |
| --- | --- |
| `TESTINGTERM_HEADED=1` | open a window for every terminal |
| `TESTINGTERM_SLOW_MO` | milliseconds to wait after every action |
| `TESTINGTERM_VIDEO` | `on`, `off`, `retain-on-failure` |
| `TESTINGTERM_PROFILE=1` | profile every terminal |
| `TESTINGTERM_TIMEOUT` | default timeout for waits and assertions |
| `TESTINGTERM_ARTIFACTS` | artifacts folder |
| `TESTINGTERM_ID` | the terminal CLI commands act on |
| `TESTINGTERM_AGENT` | `claude` or `codex` for `verify` |
| `TESTINGTERM_DEBUG=1` | print engine timing and logs to stderr |
| `TESTINGTERM_ENGINE` | path to a `testingterm-engine` binary to use instead of the bundled one |
