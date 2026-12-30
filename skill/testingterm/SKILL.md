---
name: testingterm
description: Test terminal apps (CLIs, TUIs, REPLs, anything that runs in a terminal) by running them in a real headless terminal. Read the screen, press keys, type, click pixel coordinates, wait for text, and capture screenshots, MP4 videos and performance profiles as evidence. Use it to check that a terminal program works, reproduce a bug with a video, verify a UI change visually, or write automated end to end tests for a CLI or TUI.
---

<!-- fixme: placeholder copy -->

`testingterm` runs a program inside a real terminal emulator (libghostty) that
you control. Nothing opens on the human's screen unless you pass `--headed`.
Everything is fast: a launch, a wait and a screenshot take tens of milliseconds.

There are two ways to use it. Pick the scripted one whenever you can.

## 1. Scripts: one call, all the results

Write a script with the `testingterm` library and run it with `testingterm run`.
The import resolves automatically to the CLI's own copy; nothing needs installing.

```js
// check-menu.mjs
import { launch, expect } from "testingterm";

const term = launch("node menu.js", { cols: 100, rows: 30 });
await expect(term).toHaveText("Main menu");
await term.press("Down");
await term.press("Enter");
await expect(term).toHaveText("You picked Run tests");
await term.getByText("Quit").click();
await expect(term).toHaveExited({ code: 0 });
await term.screenshot();
```

```sh
testingterm run check-menu.mjs
testingterm run check-menu.mjs --video on        # keep an MP4 of the whole run
testingterm run tests                            # every *.test.* / *.spec.* file; quoted globs work too
testingterm run -e 'const t = launch("ls -la"); await expect(t).toHaveText("package.json"); await t.screenshot()'
testingterm run record.mjs -- out.mp4            # args after -- are the script's: process.argv.slice(2) is ["out.mp4"]
```

The output lists what passed and failed, the screen at the moment of failure,
and the paths of every screenshot, video and profile. On failure it saves a
screenshot and the full scrollback automatically. Read the PNGs to see the
result.

Several cases go in one file with `test()`; each gets fresh terminals:

```js
import { test, expect } from "testingterm";

test("shows help", async ({ launch }) => {
  const term = launch(["mycli", "--help"]);
  await expect(term).toHaveText("Usage:");
});

test("rejects bad input", async ({ launch }) => {
  const term = launch("mycli frobnicate");
  await expect(term).toHaveExited({ code: 2 });
  await expect(term).toHaveText(/unknown command/i, { scrollback: true });
});
```

`test()` can also be called from a helper module the test file imports; the
tests belong to the test file that called it. Declare tests while the file
loads (top level, or a helper called there), never in a callback or inside
another test: those never run, and `run` fails the file saying so.

## 2. Step by step: drive a terminal across commands

When you don't know the steps up front, start a terminal and act one command
at a time, reading the screen after each step, like a person would.

```sh
testingterm new --name app -- npm run dev      # prints the terminal id
testingterm wait --text "ready"
testingterm screen                              # text, cursor, title, modes
testingterm clipboard                           # what the program copied (OSC 52 / OSC 5522)
testingterm clipboard --mime image/png --file shot.png   # put an image on the clipboard
testingterm paste                               # press the paste shortcut (paste event or the clipboard's text)
testingterm resume-record                       # OSC 7577 resume command (new --enable program-resume)
testingterm resume                              # quit like a terminal, start that command again
testingterm status                              # what the program reports it is doing (OSC 7501); --reports for each report
testingterm dialog                              # the file dialog the program opened (osascript, zenity, kdialog)
testingterm dialog choose fixtures/logo.png     # answer it (or: testingterm dialog cancel)
testingterm press Down Down Enter
testingterm press ctrl+c --down                 # hold a key; --up releases it
testingterm compose にほんご                     # input method text not yet committed (--end ends it)
testingterm type "hello\n"
testingterm click --text "Save"                 # waits for the text, clicks its center
testingterm click 412 230                       # pixels, as measured on a screenshot
testingterm screenshot                          # prints the PNG path; read it to look
testingterm record start   ...   testingterm record stop
testingterm close
```

With one terminal running, commands use it; with several, pass `--id <id>`
(`testingterm ls` lists them). Always `testingterm close` when done.

## Rules that keep tests reliable

- Never sleep. Wait for what you expect: `waitForText` / `--text`, `--gone`,
  `waitForStable(ms)` / `--stable` after animations and spinners (kitty graphics
  changes count too), `--idle` for output to stop, `waitForExit` / `--exit`.
- `expect(term)` and locator assertions wait until they pass or time out
  (default 5s), so they never race the program. They check again on every
  change (a new frame, title, clipboard or exit), not on a timer, so they pass
  within a millisecond of the frame that satisfies them.
- `getByText()` is strict: if the text appears more than once it errors; pick
  one with `.first()`, `.last()` or `.nth(i)`.
- Clicks only reach programs that turned on mouse reporting; `testingterm
  screen` shows `mouse on` when they did, and click output says when a click
  went nowhere. Use keys otherwise. Each mouse event is its own write, like a
  real terminal: `click(p, { count: 2 })` / `dblclick` / `click --double` is a
  real double click (second press 50ms after the first release).
- Pixel coordinates are screenshot pixels (default scale 2). `{ col, row }`
  or `--cell` address cells instead.
- `launch("a string")` runs through `sh -c` when it has shell syntax; pass an
  array to run a program directly. Use `{ isolate: true }` / `--isolate` to
  give the program an empty HOME so local config can't change results.
- Themes: `theme: "Dracula"` (or any of Ghostty's ~600 themes by name, plus
  `dark`/`light`), custom colors with `theme: { base: "Nord", background:
  "#000000", palette: { 1: "#ff5555" } }`, and `term.setTheme(...)` to switch
  while it runs. CLI: `--theme <name>` on `new` and `run`, `testingterm theme
  <name>`, `testingterm themes [filter]`.
- `theme: "ghostty"` / `"rex"` (or `:light` / `:dark`) use the human's own
  Ghostty config or Rex settings, so screenshots look like their terminal.
- `term.setFontSize(9)` zooms like cmd+minus: same window pixel size, smaller
  cells, more cols/rows, SIGWINCH with the new cell pixels. CLI: `testingterm
  font-size <points>`.
- `term.setVisible(false)` hides the terminal for programs that use visibility
  reports (mode 2033); `launch({ visible: false })` starts hidden. Only the
  reports change, not rendering or focus. CLI: `testingterm visibility
  <visible|hidden>`, `new --hidden`.
- `term.setOutputDelay(200)` puts the terminal behind, like a busy terminal or a
  slow link: output is read at once but applied 200ms later, in order, with its
  modes and query replies. Input isn't delayed and uses the modes applied so
  far. With `keyDown()`/`keyUp()` it catches a program that quits on ctrl+c and
  leaves the key's release to the shell; at startup it tests query timeouts.
  `0` catches up; `launch({ outputDelay: 200 })` starts behind. CLI:
  `testingterm output-delay <ms>`, `new --output-delay <ms>`.
- Capabilities: test how a program behaves in other terminals with
  `capabilities: "apple-terminal"` (or `xterm`, `tmux`, `basic`, `dumb`) or
  individual features like `{ mouse: false, colors: 256, kittyKeyboard: false }`.
  Disabled features act like a terminal without them: requests to enable them
  are ignored and queries report them unsupported. CLI: `--capabilities`,
  `--disable mouse,kitty-keyboard`, `--colors 16`, `--term xterm`. XTVERSION
  answers like the preset's terminal (`ghostty <version>` by default); set it
  with `capabilities: { xtversion: "kitty(0.42.1)" }` or `--xtversion`, `""`
  for no answer. Everything the terminal sends the program (keys, pastes,
  clipboard and query replies) goes out in the real terminal's write size:
  64-byte writes like Ghostty in `full`, so a big paste takes as many reads (and
  about as long) as there; `capabilities: { writeSize: 0 }` (`new --write-size
  0`) writes each one whole.
- Clipboard: each terminal has its own in-memory clipboard of MIME types, never
  the system one. `term.setClipboard("text")` or `term.setClipboard({
  "image/png": png, "text/plain": "shot.png" })` fills it; `term.paste()` with no
  text presses the paste shortcut: a program that turned on kitty paste events
  (mode 5522, `screen().pasteEvents`) gets a paste event and reads the image
  with OSC 5522, anything else gets the clipboard's text. `term.clipboard()` is
  the text, `term.clipboardData()` every MIME type the program copied. OSC 5522
  (`kittyClipboard`, on in `full`) answers listings and reads after a paste
  event; other reads need `clipboardRead: true`, or get EPERM. CLI: `testingterm
  clipboard --mime <type> --file <path>`, `--mime <type> --out <path>`, `--list`.
- Program status: what a program reports with OSC 7501, the Program Status
  Protocol (pixel's `setStatus`: working, blocked on a permission prompt,
  done...), is kept per id; the program's exit drops working and blocked ones.
  `await expect(term).toHaveStatus({ state: "blocked", kind: "permission" })`
  waits for the root record to match (pass `id` for another record, `.not`
  works); `term.status()` lists the records, root first, with `title` and `msg`
  decoded, and `term.statusReports()` every report with its time and whether it
  was accepted, cleared or ignored (and why). CLI: `testingterm status [--json]
  [--reports]`.
- File dialogs: like the clipboard, each terminal stands in for the system's
  open-file and choose-folder dialogs. A program that runs `osascript` with a
  `choose file` / `choose folder` script (from `-e`, a script file or stdin,
  inside any `tell` block, `activate` allowed; a `repeat with f in picked` loop
  that joins the paths works too), `zenity --file-selection` or
  `kdialog --getopenfilename` / `--getexistingdirectory` waits for the test
  instead of opening a desktop window. A file dialog the stand-in can't
  answer (save dialogs: `choose file name`, `zenity --save`, `kdialog
  --getsavefilename`; unknown options; script constructs like `try`) never
  reaches the desktop: it exits 1 with `testingterm: unsupported ...` naming
  the part, and the next `fileDialog()` rejects with that message. Calls
  without a file dialog go to the real tool. `const dialog = await term.fileDialog()`
  waits for one (`dialog.kind`, `types`, `multiple`, `prompt`, `folder`,
  `tool`), then `await dialog.choose("fixtures/Zork.ttf")` (an array when
  `multiple`) or `await dialog.cancel()`; the program gets exactly what the
  real tool prints. Videos and the headed window draw the dialog (a macOS
  sheet or a GTK dialog) choosing the file; screenshots don't. Delete test-only
  "fake file pick" env vars. An app that runs `/usr/bin/osascript` by full
  path can use `${TESTINGTERM_FILE_PICKER}/osascript` instead. CLI:
  `testingterm dialog [--json]`, `dialog choose <path...>`, `dialog cancel`.
- Input methods (Japanese, Chinese, Korean, dead keys): `await
  term.compose("にほんご")` stands in for text still being composed. The
  terminal draws it underlined at the cursor like Ghostty (even a hidden
  cursor, so it shows where a program left it), and the program receives
  nothing; `screen().composition` is `{ text, col, row, width }` or null, and
  it is never in `text()` or locators. While it lasts, `press()` sends what
  Ghostty sends for keys the input method holds (nothing, so `press("Enter")`
  must not submit a half word), `type("日本語")` commits it, `compose("")`
  ends it. A real input method usually commits on Enter: do that with
  `type()`. CLI: `testingterm compose <text>`, `compose --end`.
- Keys: `Enter`, `Tab`, `Escape`, `Backspace`, `Up`, `Down`, `Left`, `Right`,
  `Home`, `End`, `PageUp`, `PageDown`, `F1`-`F12`, `space`, characters, and
  modifiers: `ctrl+c`, `shift+Tab`, `alt+x`, `cmd+s`.
- Holding a key: `await term.keyDown("ctrl+c")`, wait for something, `await
  term.keyUp("ctrl+c")`. `press()` sends a key's press and release together;
  a person holds it for tens of milliseconds, long enough for a program to quit
  in between and leave the release to the shell. The release is encoded with
  the modes in effect at `keyUp()`, so nothing is sent unless kitty key event
  reporting is on then. A modifier alone works (`keyDown("shift")`) and
  applies to `press()` and the mouse until released. No key repeat. CLI:
  `testingterm press <key> --down`, `--up`.
- Reads, waits, screenshots and videos see what a real terminal shows: while
  a program has a synchronized update (mode 2026) open they see the frame from
  before it, so `waitForText` never resolves on a half-drawn screen. An update
  left open shows after 1 second.
- One-frame glitches: checks only see the screen when they run, so to prove
  something is never shown, capture every frame: `const { frames } = await
  term.frames(async () => { await term.type("a"); await term.waitForText("done"); })`,
  then assert on `frames.map((f) => f.text)`. Add `{ pixels: { region } }` for
  apps drawn with kitty graphics. CLI: `testingterm frames start|stop`.

## Evidence for the human

- Screenshots: `term.screenshot()` / `testingterm screenshot`.
- The window title is not in any image by default. `launch(cmd, { titleBar: true })`,
  or `--title-bar` on `run` or `new`, draws it in a bar above the grid. To only
  check it, use `await expect(term).toHaveTitle("...")`.
- Pixels in a test: `term.pixels({ region })` returns raw RGBA (`at(x, y)` ->
  `[r, g, b, a]`), so you can assert colors and images without decoding PNGs.
  To wait for a color, `await expect(term).toHaveColorAt({ x, y }, "#rrggbb",
  { tolerance })` waits like the other assertions.
- Videos: `launch(cmd, { record: true })`, `--video on` on `run`, or `testingterm
  record start|stop`. Videos show the pointer, clicks and keys pressed.
  Recordings run side by side: inside a `--video on` test, `const { path } =
  await term.startRecording({ fps: 60 })` / `term.stopRecording(path)` adds a
  high-fps clip of one moment. `stopRecording()` never stops the run's video.
  Recording never delays input or output, even on a busy machine; when the
  encoder falls behind the video drops frames (`droppedFrames` from
  `stopRecording()`), so don't time anything by a video's frames.
- Let the human watch live: `--headed` on `run` or `new` opens a window, and
  `--slow-mo 300` makes it easy to follow.
- Profiles: `{ profile: true }`, `--profile`, or `testingterm profile
  start|stop` record output timing, CPU and memory, and every action.
  CPU and memory cover the program's whole process tree, with a track per
  process, read every 50ms, at the profile's start and stop, and at the
  program's exit; on macOS they add wakeups/s (and energy in mW on Apple
  silicon), the numbers to watch for idle energy use.
  `metadata.summary.program` has the averages. Open them at
  https://ui.perfetto.dev.
- The `terminal` track measures the terminal's own engine process the same
  way (one engine per terminal), and `metadata.summary.terminal` adds
  `output_ms` / `parse_ms`: what consuming the program's output cost, kitty
  image decoding included. Each `output` span lasts as long as the terminal
  took on that chunk. Headless, nothing renders unless a screenshot or
  recording asks, so start a recording during the profile to see
  `video frame` render spans.
- Your own profiler (`sample`, `perf`): take the pid from
  `(await term.info()).programPid` or `await term.processes()` (`testingterm
  processes`), never `ps`/`pgrep` by name, which can pick another test's process.

## Checks that are hard to write in code (experimental)

`await term.verify("the table is aligned and the header is bold")` or
`testingterm verify "<statement>"` asks Claude Code or Codex (whichever is
installed, with its own sign-in) to inspect the terminal and decide. It fails
the test with the agent's reason and saves a screenshot and notes. Prefer
plain assertions; use this for visual or fuzzy checks.

## Reference

`testingterm --help` and `testingterm <command> --help` list every command and
option. The library is typed: every method has documentation in its `.d.ts`.
