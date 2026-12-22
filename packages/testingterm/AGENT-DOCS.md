<!-- fixme: placeholder copy -->
# testingterm: documentation for agents

Paths are relative to `packages/testingterm/`. Public exports: `src/index.ts`. Every public method has a doc comment in its `.d.ts`.

## Where things are

| path | contents |
| --- | --- |
| `src/index.ts` | `launch`, and re-exports of everything public |
| `src/terminal.ts` | `Terminal`: input, waits, screen reads, screenshots, recording, profiling, `verify` |
| `src/locator.ts` | `Locator` from `terminal.getByText()`: strict text matching, `click`, `hover`, `nth` |
| `src/expect.ts` | `expect()`: waiting assertions for terminals and locators, plain checks for values |
| `src/observe.ts` | `until()`: the loop every assertion and locator wait runs, reading again each time the engine's state version moves |
| `src/runner.ts` | `test()`, and how `testingterm run` loads files, retries, and collects artifacts; a test belongs to the file `callSite()` finds on its `test()` call's stack when that is a file `run` was given, else to the file being imported (the `scopes` AsyncLocalStorage); a file's tests are taken when it finishes loading, and any registered test never taken (declared later, or with no file) fails its file at the end of the file or the run, or sets exit code 1 if it comes after the run; `giveArgv` makes `process.argv` a getter that answers `[execPath, <file>, ...args after --]` for the file in the current `scopes` context, since files run at once in one process, and the resolve hook gives each run file's own `import ... from "node:process"` a copy whose `argv` is that file's; and `hookResolution` points every `"testingterm"` import at the runner's own copy |
| `src/context.ts` | settings, scopes and the test registry, kept on `globalThis[Symbol.for("testingterm")]` so every copy of testingterm in a process (one a test file imports by path) shares them with the runner; `callSite()`, the one place that reads a stack to find the user's file and line (the outermost file `run` was given, else the nearest frame outside testingterm's `src/` and `dist/`), used for test ownership and `verify`'s excerpt |
| `src/types.ts` | `LaunchOptions`, `Screen`, `Box`, `VerifyOptions` and the other public types |
| `src/capabilities.ts` | capability presets, including each preset's XTVERSION answer and pty write size (`writeSize`: 64 full like Ghostty, 128 xterm, 16384 tmux, 0 = whole writes otherwise); `../../engine/crates/core/src/filter.rs` enforces them on program output and resolves the default `ghostty <vendored libghostty-vt version>` answer |
| `../../engine/crates/ghostty-vt/src/lib.rs` | the binding to libghostty-vt; the in-memory clipboard (MIME → bytes) and the clipboard read/write callbacks that answer OSC 52 and OSC 5522 under `ClipboardPolicy`; libghostty-vt itself parses OSC 5522, chunks replies and keeps paste-event passwords (local patch 0008 tells the callbacks which protocol asked) |
| `../../engine/crates/core/src/pty.rs` | the pty; `Writer` cuts every write into `capabilities.write_size()` pieces, each its own write() as in Ghostty's `queueWrite` (a bracketed paste is three writes, marker, text, marker, as Ghostty queues them; `encode_input` in engine.rs returns the writes), writes the pieces the pty takes at once (O_NONBLOCK for that call only) and queues the rest on a `pty-writer` thread, in order, so a program that doesn't read never stalls the engine |
| `src/sync.ts` | `theme: "ghostty"` and `theme: "rex"`: reading Ghostty config files and Rex settings |
| `src/ai.ts` | experimental `verify`: runs Claude Code or Codex over ACP against a terminal |
| `src/engine.ts` | the JSON-lines protocol to the Rust engine (stdio for scripts, a unix socket for the CLI) |
| `src/paths.ts`, `src/engine-fetch.ts` | where the engine binary is found; when an install lacks it, the download from the npm registry into `<state dir>/engines/<version>/<target>/` |
| `src/instances.ts` | the records of running terminals (`<state dir>/instances/<id>.json`) and their sockets; a `testingterm new` engine's stderr goes to `<state dir>/logs/<id>.log`, which a clean `close` deletes and `new` prunes a day after its terminal was found gone (`forgetInstance` restarts the log's day) |
| `src/cli/` | the `testingterm` CLI; `help.ts` holds every command's help text; `main.ts` exits quietly with 141 on EPIPE (or ENOTCONN or ECONNRESET, how a socket reports it) from stdout or stderr, after `endEngines()` (src/engine.ts) has closed the script terminals and their artifacts are written; `new` stops an engine that never says it is listening |
| `../../engine/crates/core/src/engine.rs` | the engine: requests, waits, input queue, screenshots, recording, profiles |
| `../../engine/crates/core/src/resume.rs` | OSC 7577 program resume: the token, report checks (with its own SHA-256), the record and report log |
| `../../engine/crates/core/src/status.rs` | OSC 7501, the Program Status Protocol: parses each report like upstream libghostty-vt (`program_status.zig`), keeps one record per id (clear removes a subtree, 256 at most, least recently updated evicted, exit and OSC 133 A drop working/blocked, RIS drops all) and a log of the last 1000 reports; `OutputScanner` in `frames.rs` finds reports, prompts and RIS in the same pass that finds mode 2026; the `?` query is answered in `write_chunk` when `programStatus` is on |
| `../../engine/crates/core/src/picker.rs` | the file dialog stand-ins: the engine binary run as `osascript`, `zenity` or `kdialog` (`lib.rs` `main` dispatches on argv[0]) through symlinks in `<socket dir>/file-picker-<hash of the engine path>/`, made once per engine path by `install()`; `pty.rs` puts that folder first on the program's PATH and sets `TESTINGTERM_FILE_PICKER` and `TESTINGTERM_FILE_PICKER_SOCKET`. It answers osascript choose file/folder scripts from `-e`, a script file (a compiled one, or text in another encoding, through `osadecompile`) or stdin (replayed to the real tool through a pipe when it passes through), in a small AppleScript subset where any `tell` target with balanced parentheses and `activate` are ignored; `zenity --file-selection` and `kdialog --getopenfilename`/`--getexistingdirectory` with known options. It asks the engine over the terminal's socket (`dialog` op, action `open`) and prints what the real tool prints (osascript aliases/POSIX paths/HFS text, the `User canceled. (-128)` error with its source range, after the file name for a script file, the file name alone for a compiled one). A call with a file dialog it can't answer (`choose file name` or any choose command outside its subset, also raw `«event sysostdf»`, `NSOpenPanel`/`NSSavePanel`, a choose command in a string the script runs with `run script` or `do shell script`, and JXA `chooseFile`/`chooseFolder`/`chooseFileName`/panels named anywhere in the script, with `-l JavaScript` or in a script compiled from JavaScript; `-s`/`-i` with a choose script; zenity `--save` or unknown options with `--file-selection`; kdialog save/URL modes or unknown options beside a file mode) never runs the real tool: it sends action `unsupported` with the error, prints `testingterm: <error>` and exits 1. Calls without a file dialog, no socket variable, or a socket nobody listens on any more exec the real tool's resolved path from the rest of PATH (`/usr/bin/osascript` first), or fail with 127 like a missing command; zenity's `--timeout` exits 5 unanswered. `install()` only uses a 0700 folder this user owns inside a sockets folder it owns that others can't write |
| `../../engine/crates/core/src/dialog.rs` | open file dialogs, oldest first, and refused ones (`refuse()`, numbered in the same sequence; the wait, or a `choose`/`cancel` without a dialog id, that reaches one fails with its error and takes it): what `fileDialog()` reports, `choose()` checks, and the choose/cancel animation (folder shown, rows highlighted at 250ms, button pressed at 550ms, closed at 750ms; cancel 250ms) that plays only when someone watches (overlay on and a recording or the headed window), else the answer goes out at once; the program's exit and `close` cancel dialogs nobody answered, a stand-in that disconnects fails its pending answer |
| `../../engine/crates/core/src/raster.rs` | the CPU renderer used for screenshots, videos and the headed window; the overlay (pointer, ripple, file dialog, caption) is drawn only into videos and the headed window |
| `../../engine/themes/ghostty.tsv` | Ghostty's themes, generated by `node scripts/themes.ts`; `src/themes.gen.ts` holds their names |
| `../../skill/testingterm/SKILL.md` | the skill `testingterm setup` installs for coding agents |

## The model

`launch()` starts the engine (one process per terminal) and returns a `Terminal` right away; requests queue until the engine is up. The engine runs the program in a pty, feeds its output to libghostty-vt, and answers requests. Waits run inside the engine and resolve the moment their condition holds, so nothing polls. Assertions and locators check their condition in JS with `until()` (`src/observe.ts`): every read (`screen`, `find`, `pixels`, `clipboard`, `resume`, `status`, `scrollback`) answers with a `version` that moves whenever anything a test reads changes (the presented frame, the title, the clipboard, the resume record, each OSC 7501 status report, the program's exit; `state_version()` in `engine.rs`), and a read sent with `after: <version>` is held by the engine until the version moves past it or its `timeout` runs out. So an assertion checks once per change, never on a timer. Held reads and text, regex and gone waits are checked as each frame is presented (`check_waits(now, Checking::Frame)` from `presented()`), so a read held at a version gets the first frame presented after it, even when one batch of output presents several. Frames presented while JS sends its next read (a fraction of a millisecond) can be skipped; `frames()` sees every one. Held `status` reads are answered right after each OSC 7501 report (`Checking::Status` from `write_chunk`), even inside an open update, so they see the first report after their version even when one batch holds several; later reports in that batch can be skipped the same way, and `statusReports()` has them all. Input is queued with a few milliseconds between keys (60ms after a lone Escape) so programs read one key at a time, the way they would from a person.

Everything that looks at the screen sees the presented screen, the frame a real terminal would show: waits, `screen()`/`text()`/`styles()`/`find()`/locators and the cursor, screenshots, `pixels()`, video frames and the headed window. A frame is presented after each batch of output outside a synchronized update (mode 2026) and when an update ends; while a program has an update open, reads see the frame from before it opened, so a wait never resolves on a half-drawn screen. An update left open is presented after 1 second (Ghostty's `sync_reset_ms`), or when the program's output ends, and pending waits resolve then without more output; `waitForStable` never resolves while an update is open. `frames()` records exactly these frames. Program state that isn't drawn is live: the title, the modes in `screen()`, the clipboard, answers to queries, resume records, status records, and `scrollback()`; `{ scrollback: true }` waits check once the update is presented. The engine keeps the presented frame in the libghostty render state it reads screens from, which it only updates when a frame is presented (`presented()` and `kept()` in `engine.rs`), so holding a frame costs no copy.

Coordinates for mouse actions are pixels in screenshot space (padding included, scaled by `scale`), or cells with `{ col, row }`. `find()` and `getByText().box()` return both.

Every terminal also listens on a unix socket and is listed by `testingterm ls`, so the CLI and agents can inspect a terminal a running script opened.

## Library API

```ts
launch(command?: string | string[] | LaunchOptions, options?: LaunchOptions): Terminal   (capabilities: preset or features, e.g. { mouse: false, writeSize: 0 }; writeSize is bytes per write() to the program, 64 in full like Ghostty, 0 = whole)

terminal.screen() / text() / scrollback() / styles() / info() / clipboard() / clipboardData()
terminal.info() -> { pid, programPid, cols, rows, cellWidth, cellHeight, fontSize, width, height, exited, exitCode, visible, ... }   (pid is the engine; programPid is the program, null once it exited)
terminal.processes() -> [{ pid, ppid, name }]   (the program and its live descendants, program first; [] once it exited; use these instead of ps/pgrep)
terminal.type(text, { delay }) / press(keys, { count }) / paste(text?)   (no text = the paste shortcut: a kitty paste event (OSC 5522) when the program turned on mode 5522, else the clipboard's text/plain, bracketed per mode 2004, or nothing)
terminal.click(point, { button, count, modifiers }) / dblclick / move / down / up / drag(from, to, { steps = 5, duration = 0, button, modifiers }) / wheel(lines, at?)   (every mouse event is its own write, like a real terminal: press and release 5ms apart, the next click of a count 50ms after the last release, one wheel notch per line 5ms apart (scroll(lines) moves history at once); click resolves after the last release)
terminal.getByText(text | RegExp, { exact }) -> Locator: first() last() nth(i) all() count() box() waitFor() click() hover()
terminal.find(text | RegExp) -> Box[]
terminal.waitForText / waitForGone / waitForIdle(ms) / waitForStable(ms) / waitForTitle / waitForExit
terminal.screenshot({ path, name, cursor }) -> { path, width, height }
terminal.pixels({ region: { x, y, w, h }, cursor }) -> { x, y, width, height, rgba, at(x, y) -> [r, g, b, a] }
terminal.frames(action, { pixels: true | { region, cursor }, maxFrames = 10000 }) -> { result, frames: [{ at, text, screen, pixels() }] }   (every frame shown while action ran: each mode 2026 update end and each output batch outside one; identical frames dropped)
terminal.startRecording({ path, fps }) -> { path } / stopRecording(path?) -> { path, durationMs, droppedFrames }   (any number at once, each with its own path and fps, frames rendered once for all; stopRecording() stops the latest startRecording one and never the record: true / --video one, which close() finishes; recording never delays input or output: an encoder that falls behind drops frames, counted in droppedFrames)
terminal.startProfile({ path }) / stopProfile()   ("program" counters sum the process tree: cpu_percent, rss_mb, macOS interrupt_wakeups_per_s, pkg_idle_wakeups_per_s, energy_mw on Apple silicon; read every 50ms, when the profile starts and stops, and when the program exits, so work right before stopProfile() or the exit counts; children reaped between samples count; time after exit counts as zero; one track per process with its own usage, up to 32; averages in metadata.summary.program. The "terminal" track is this terminal's engine process read the same way (one engine per terminal; includes testingterm's screen reads, screenshots and video work); metadata.summary.terminal adds output_batches, output_ms, parse_ms; each "output" span lasts as long as the terminal took on that chunk, args.parse_ms = time in libghostty's parser, kitty decode included. Render spans only appear while a screenshot, pixel read or recording renders (a headed window draws untimed, on the terminal track); "video frame" spans on tid 5 are render-thread times)
terminal.resize(cols, rows) / signal(name) / focus(bool) / scroll(lines)
terminal.setVisible(bool)   (visibility reports, mode 2033: hidden sends CSI ? 999 ; 2 n, shown CSI ? 999 ; 1 n, only on a change while the mode is on; CSI ? 998 n answers with it; launch({ visible: false }) starts hidden; rendering, screenshots and focus unchanged)
terminal.setFontSize(points) -> { cols, rows, cellWidth, cellHeight }   (zoom like cmd+plus/minus: window keeps its pixel size, cells resize, grid recomputed, SIGWINCH; 4 to 96; the launch font size is 13 unless set)
terminal.setClipboard(text | { [mime]: string | Uint8Array })   (one in-memory clipboard of MIME types; OSC 52 sees text/plain; clipboard() is the text/plain, clipboardData() -> { [mime]: Uint8Array } includes OSC 5522 writes; OSC 52 reads and OSC 5522 data reads without a paste event's one-time password need capabilities: { clipboardRead: true }, an OSC 5522 request for just the type list is always answered (one that also asks for data is refused whole, like kitty); kittyClipboard is on in full, off in other presets; primary selection reads/writes get ENOSYS)
terminal.resumeRecord() -> { pid, time, argv, cwd } | null / resumeReports() -> [{ verdict, reason?, pid?, time?, argv?, cwd? }]
terminal.resume(options?) -> Terminal   (OSC 7577: needs capabilities: { programResume: true }; quits like a terminal, keeps the record, starts its argv in its cwd, same isolated HOME)
terminal.status() -> [{ id, state, kind, progress, app, title, msg }] / statusReports() -> [{ at, verdict, reason?, body, record? }]   (OSC 7501, recorded always: one record per id, root (id null) first, a report replaces its record whole, app falls back to the nearest ancestor's, state=clear removes the id and everything beneath it (no id: everything), the exit drops working/blocked; title/msg base64-decoded, null when not sent; unknown keys and values a state doesn't take are skipped, a missing/unknown state, bad id, bad text or broken limit ignores the report with a reason; the last 1000 kept; at is ms since the epoch. The capability programStatus (on in full) only decides whether `OSC 7501 ; ?` gets an answer)
terminal.fileDialog({ timeout }) -> { id, kind: "open" | "folder", tool: "osascript" | "zenity" | "kdialog", types, multiple, prompt, folder, choose(paths), cancel() }   (waits in the engine for the oldest unanswered dialog, or rejects with `unsupported ...` when the oldest is one the stand-in refused; choose() resolves relative paths from process.cwd(), checks they exist and are files (open) or folders (folder), more than one only when multiple, types not enforced; both resolve once the dialog closed and the program has its answer, after the animation when a video records or headed; drawn as an overlay: overlay: false hides it, screenshots and pixels() never show it)
terminal.setTheme("Dracula" | { base, background, foreground, cursor, cursorText, palette })
themes   (every bundled Ghostty theme name)
terminal.verify(statement, { agent, model, effort, interact, timeout, artifacts, soft })   experimental
terminal.close() -> { video?, profile? }

expect(terminal).toHaveText / toHaveScreen / toHaveTitle / toHaveClipboard / toHaveResumeRecord({ argv, cwd }) / toHaveStatus({ id?, state?, kind?, progress?, app?, title?, msg? })   (some record has these fields; id left out means the root record) / toHaveColorAt(point, "#rrggbb", { tolerance }) / toHaveCursorAt / toHaveExited({ code })   (.not works)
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
| `TESTINGTERM_THEME` | default theme for every terminal |
| `TESTINGTERM_CAPABILITIES` | default capabilities preset for every terminal |
| `TESTINGTERM_GHOSTTY_CONFIG_DIRS` | where `theme: "ghostty"` looks for Ghostty config, instead of the usual places |
| `TESTINGTERM_TIMEOUT` | default timeout for waits and assertions |
| `TESTINGTERM_ARTIFACTS` | artifacts folder |
| `TESTINGTERM_ID` | the terminal CLI commands act on |
| `TESTINGTERM_AGENT` | `claude` or `codex` for `verify` |
| `TESTINGTERM_FILE_PICKER` | set by the terminal for the program: the folder holding its `osascript`, `zenity` and `kdialog` stand-ins (also first on its PATH), for apps that run `/usr/bin/osascript` by full path |
| `TESTINGTERM_FILE_PICKER_SOCKET` | set by the terminal for the program: the socket the stand-ins answer dialogs through; without it they run the real tool |
| `TESTINGTERM_DEBUG=1` | print engine timing and logs to stderr |
| `TESTINGTERM_ENGINE` | path to a `testingterm-engine` binary to use instead of the bundled one |
| `TESTINGTERM_HEADED_ENGINE` | the same for `testingterm-engine-headed` |
| `npm_config_registry` | registry a missing engine is downloaded from (default `https://registry.npmjs.org`; npm sets it for scripts it runs) |
