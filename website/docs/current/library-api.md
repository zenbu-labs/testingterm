---
title: Library API
description: Everything exported by the testingterm package.
---
<!-- fixme: placeholder copy -->

```js
import { launch, expect, test, Terminal, Locator, ghosttyThemes, rexThemes, capabilityPresets } from "testingterm";
```

Every method has a doc comment in the package's type definitions, so editors show it inline.

## launch

```ts
launch(command?: string | string[] | LaunchOptions, options?: LaunchOptions): Terminal
```

| Option | Default | Description |
| --- | --- | --- |
| `command` | your shell | String (runs through `sh -c`) or argv array |
| `cwd` | current directory | Working directory |
| `env` | | Extra variables; `undefined` removes one |
| `cols`, `rows` | `100`, `30` | Grid size |
| `fontSize` | `13` | Points |
| `scale` | `2` | Pixel density of screenshots and video |
| `padding` | `8` | Points around the grid |
| `theme` | `"dark"` | Name, `"ghostty"`, `"rex"`, or colors; see [themes](themes) |
| `capabilities` | `"full"` | Preset or features; see [capabilities](capabilities) |
| `timeout` | `5000` | Default for waits, locators and assertions |
| `isolate` | `false` | Empty `HOME` and XDG folders |
| `record` | `false` | `true` or a path: record a video from launch |
| `fps` | `30` | Video frame rate |
| `overlay` | `true` | Draw pointer, clicks and keys in video |
| `titleBar` | `false` | Draw a bar with the window title above the grid; see [the window title](artifacts#the-window-title) |
| `profile` | `false` | `true` or a path: record a profile from launch |
| `artifacts` | run folder | Where files go |
| `name` | program name | Used in file names and `testingterm ls` |
| `cursor` | `true` | Draw the cursor in screenshots |
| `visible` | `true` | `false` starts hidden, like a background tab that was never shown: visibility reports (mode 2033) say hidden until `setVisible(true)` |
| `outputDelay` | `0` | Apply the program's output this many milliseconds after reading it; see `setOutputDelay` |
| `headed` | `false` | Show a window ([headed mode](headed)) |
| `slowMo` | `0` | Milliseconds to wait after each action |

## Terminal

### Reading

Reads return the screen as the terminal presents it: during a synchronized update (mode 2026), the frame from before the update. See [waiting and assertions](waiting-and-assertions#explicit-waits).

| Method | Returns |
| --- | --- |
| `screen()` | `{ text, lines, cols, rows, cursor, composition, title, altScreen, mouseTracking, bracketedPaste, pasteEvents, kittyKeyboard, visibilityReports, exited, exitCode, signal }`; `composition` is `{ text, col, row, width }` while `compose()` text is showing, else null |
| `text()` | The visible screen as text |
| `scrollback()` | Everything printed, including lines scrolled away |
| `styles()` | Rows of spans: `{ text, col, fg, bg, bold, italic, faint, underline, overline, strikethrough, inverse }` |
| `clipboard()` | The clipboard's text/plain: what the program last copied with OSC 52 or OSC 5522, or `null`. testingterm keeps its own in-memory clipboard and never touches the system one |
| `clipboardData()` | Every MIME type on the clipboard as `{ [mime]: Uint8Array }`, including what the program wrote with OSC 5522 |
| `resumeRecord()` | The program's OSC 7577 resume record `{ pid, time, argv, cwd }`, or `null`. After `close()`, the record the terminal kept. Needs `capabilities: { programResume: true }`, see [program resume](capabilities#program-resume-osc-7577) |
| `resumeReports()` | Every OSC 7577 report, oldest first: `{ verdict, reason?, pid?, time?, argv?, cwd? }` |
| `status()` | What the program reports it is doing with OSC 7501, the [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) (pixel's `setStatus`): one record per id, the root record (`id: null`) first, as `{ id, state, kind, progress, app, title, msg }` with `title` and `msg` decoded and `null` for anything not reported. A report replaces its id's record, a record without `app` shows its nearest ancestor's, `state=clear` removes a record and every record beneath it, the program's exit (or a new shell prompt) drops `working` and `blocked` records, and a full reset drops all. Recorded in every terminal; see [`programStatus`](capabilities#features) for the support query |
| `statusReports()` | Every OSC 7501 report, oldest first (the last 1000): `{ at, verdict, reason?, body, record? }`. `at` is when it arrived (ms since the epoch), `verdict` is `accepted`, `cleared` or `ignored` (with the `reason`: no state or an unknown one, a bad id, bad base64 or text, a broken size limit), `body` is the report as sent and `record` what an accepted or cleared report said. Unknown keys and values a state doesn't take are skipped, as the spec says, without ignoring the report |
| `find(text)` | Every match: `{ text, row, col, width, x, y, w, h, center }` |
| `info()` | `{ pid, programPid, cols, rows, cellWidth, cellHeight, fontSize, width, height, padding, titleBarHeight, scale, title, exited, exitCode, recordings, profiling, uptimeMs, visible }`. `pid` is the engine's process id and `programPid` the program's, `null` once the program has exited. `recordings` lists the paths being recorded |
| `processes()` | The program and all its live descendants as `{ pid, ppid, name }`, the program first, then breadth first (up to 1024); `[]` once the program has exited. Use it or `programPid` to attach a profiler (`sample`, `perf`) instead of finding the process by name with `ps` or `pgrep` |

### Input

| Method | Notes |
| --- | --- |
| `type(text, { delay })` | `\n` presses Enter; `delay` ms go between characters, not after the last |
| `press(keys, { count })` | `"Enter"`, `"ctrl+c"`, or an array |
| `keyDown(key)`, `keyUp(key)` | Hold one key or chord and release it later; the release is encoded with the modes in effect then. Held modifiers apply to `press()` and the mouse. See [holding a key](driving-the-terminal#holding-a-key) |
| `paste(text?)` | Bracketed paste when enabled. Without text, press the paste shortcut: a kitty paste event (OSC 5522) when the program turned on mode 5522, else the clipboard's text, or nothing |
| `compose(text)` | An input method's uncommitted text, drawn underlined at the cursor; the program gets nothing. `press()` sends nothing while it lasts (like Ghostty), `type()` commits, `compose("")` ends it. See [input methods](driving-the-terminal#input-methods) |
| `click(point, { button, count, modifiers })` | Point is `{ x, y }` pixels or `{ col, row }`; returns `{ sent }`. Press and release are separate writes 5ms apart; each next click of `count` follows the last release after 50ms |
| `dblclick(point)`, `move(point)`, `down(point)`, `up(point)` | `dblclick` is `click` with `count: 2` |
| `drag(from, to, { steps, duration, button, modifiers })` | `steps` even moves (default 5), 5ms apart; `duration` ms spreads them evenly over that time instead, so one shorter than `steps` × 5ms is faster than the default |
| `wheel(lines, at?)` | Positive scrolls down; one notch per line, 5ms apart (`scroll(lines)` moves the history at once) |
| `resize(cols, rows)`, `signal(name)`, `focus(bool)`, `scroll(lines)` | |
| `setFontSize(points)` | Zoom like cmd+plus/minus (4 to 96 points; the launch font size is 13 unless set): the window keeps its pixel size, the cells change size and the grid is recomputed, and the program gets `SIGWINCH` with the new cell pixel size. Returns `{ cols, rows, cellWidth, cellHeight }` |
| `setVisible(bool)` | Show or hide the terminal for programs that asked for visibility reports (mode 2033). Only the reports change; see [other input](driving-the-terminal#other-input) |
| `setOutputDelay(ms)` | Apply the program's output `ms` later than it is read, like a terminal that is behind; `0` catches up. See [a terminal that is behind](driving-the-terminal#a-terminal-that-is-behind) |
| `setTheme(theme)` | Switch theme live |
| `setClipboard(contents)` | Replace the in-memory clipboard: a string is text/plain, `{ "image/png": bytes, "text/plain": "shot.png" }` holds several MIME types. Programs read it with OSC 52 (text, needs `capabilities: { clipboardRead: true }`) or OSC 5522, and `paste()` pastes it |
| `fileDialog({ timeout })` | Wait for the program to open a file dialog (or take the oldest one open): `{ id, kind, tool, types, multiple, prompt, folder, choose(paths), cancel() }`. See [file dialogs](driving-the-terminal#file-dialogs) |

### Every frame

`frames(action, { pixels, maxFrames })` runs `action` and returns `{ result, frames }`: every distinct frame the terminal presented while it ran, oldest first. A frame is the screen when a synchronized update (mode 2026) ends, and after each batch of output outside one, so a glitch that was on screen for one frame is in the list. Frames identical to the one before (text, colors, cursor and kitty graphics) are left out, and so is the screen before the action.

| Frame field | |
| --- | --- |
| `at` | Milliseconds since `frames()` started |
| `text` | The screen as text, like `text()` |
| `screen` | The same shape as `screen()` |
| `pixels()` | The frame's rendered pixels, the same shape as `pixels()`. Only with the `pixels` option |

`pixels: true` (or `{ region, cursor }`, like `pixels()`) renders each frame when it is captured, for programs that draw with kitty graphics and have no useful text. A whole window can be about 10 MB per frame before compression, so a region is much cheaper. If the terminal shrinks during the capture, the region is clipped to the frame (0x0 when none of it is left). The pixels stay readable until the next `frames()` call on the terminal or until it closes. `maxFrames` (default 10000) stops the capture with an error instead of growing without bound. One `frames()` call at a time per terminal. See [every frame](waiting-and-assertions#every-frame).

### Waiting

`waitForText(text | RegExp, { timeout, scrollback })`, `waitForGone(text)`, `waitForIdle(ms)`, `waitForStable(ms)`, `waitForTitle(text)`, `waitForExit()`. See [waiting and assertions](waiting-and-assertions).

### Artifacts and lifecycle

| Method | Notes |
| --- | --- |
| `screenshot({ path, name, cursor })` | `{ path, width, height }` |
| `pixels({ region, cursor })` | Raw RGBA of the frame or a `{ x, y, w, h }` region: `{ x, y, width, height, rgba, at(x, y) }`. See [pixels](artifacts#pixels) |
| `startRecording({ path, fps })` | Starts a video next to any already running, each with its own path and fps (up to 60); returns `{ path }`. Starting a second one to the same path is an error |
| `stopRecording(path?)` | Stops the recording at `path`, or the latest one `startRecording` started; returns `{ path, durationMs, droppedFrames }`. Never stops the video recorded from launch (`record: true`, `--video`), which finishes on `close()`. `droppedFrames` counts frames the encoder had no time for; the video shows the previous frame longer instead |
| `startProfile({ path })`, `stopProfile()` | Path of the trace |
| `verify(statement, options)` | [Experimental](verify) |
| `close()` | Stops the program and finishes every recording; returns `{ video, profile }` (`video` is the one recorded from launch) |
| `resume(options?)` | Closes the terminal (the resume record is kept) and starts the record's command in a new terminal with the same options plus `options`. Returns the new `Terminal` |

Properties: `id`, `name`, `command`, `artifacts`, `timeout`, `capabilities`, `socket`.

## Locator

`terminal.getByText(text | RegExp, { exact })` returns a locator with `first()`, `last()`, `nth(i)`, `all()`, `count()`, `isVisible()`, `box()`, `waitFor({ state })`, `click()`, `dblclick()`, `hover()`. Actions wait for the text and fail if it matches more than one place. `exact: true` matches only where the text has whitespace or the line's edge on both sides.

## expect

| Target | Matchers |
| --- | --- |
| `expect(terminal)` | `toHaveText`, `toHaveScreen`, `toHaveTitle`, `toHaveClipboard`, `toHaveResumeRecord`, `toHaveStatus`, `toHaveColorAt`, `toHaveCursorAt`, `toHaveExited` |
| `expect(locator)` | `toBeVisible`, `toHaveCount` |
| `expect(value)` | `toBe`, `toEqual`, `toBeTruthy`, `toContain`, `toMatch`, `toBeGreaterThan`, `toBeLessThan` |

All support `.not`. Terminal and locator matchers wait until they pass or time out, checking again each time the screen (or the title, clipboard, resume record or exit) changes.

## test

```ts
test(name: string, fn: (context: { launch, name, artifacts }) => unknown, options?: { timeout?: number; retries?: number }): void
test.only(...)
test.skip(...)
```

## Errors

Failures throw errors with a readable `message` and, where it helps, a `screen` property with the screen text: `AssertionError`, `LocatorError`, `EngineError`, and `VerifyError` from `verify`.
