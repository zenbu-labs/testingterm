---
title: Changelog
description: What changed in each version.
---
<!-- fixme: placeholder copy -->

## 0.0.65

- A terminal too large for a video (more than 3840x2160 pixels, either way round) is recorded at half its size, or smaller if it has to be. It used to end without a video and without an error. (#137)

## 0.0.64

- A script whose interpreter doesn't exist says so in the terminal, names the interpreter and exits with 127. It used to end with a Rust crash message. This includes scripts with Windows line endings, where the interpreter's name ends in `\r`. (#134)
- Any other program the system can't run makes `launch` fail with the system's error, not that crash message. (#134)

## 0.0.63

- `launch({ titleBar: true })` draws a bar with the window title above the grid in screenshots, `pixels()`, videos and the headed window. CLI: `--title-bar` on `run` and `new`. (#133)
- After upgrading, close terminals that `testingterm new` started with an older version and start them again: `wheel` and `find --regex` need a terminal from this version. (#133)

## 0.0.62

- When the system refuses to start a program on a new terminal, `launch` tries again on another one for a moment. On macOS this can happen while many terminals start and close at once. (#129)
- That error is no longer shown as "command not found", which now only means that the program doesn't exist. (#129)

## 0.0.61

- With a feature switched off through `capabilities`, the terminal answers questions about its mode (`CSI ? n $ p`) in the order they were asked. That answer used to come after the ones to later questions, so a program that stops reading at the device attributes could miss it. (#127)

## 0.0.60

- CLI commands always exit once they are done. `testingterm new` was once seen hanging after its terminal had started, because its connection to the terminal never finished closing. (#124)

## 0.0.59

- On macOS, `launch` tries again for a moment when the system refuses a terminal device ("failed to openpty: Device not configured"), which can happen when many terminals start and close at once. (#123)
- `testingterm new` and `resume` report a terminal that failed just after the command connected to it, instead of printing an id for it.

## 0.0.58

- Screenshots and video frames of programs that draw their screen as one kitty image are drawn faster. An opaque image shown at its own size is copied row by row instead of pixel by pixel. (#121)

## 0.0.57

- Recording a video takes less CPU while the screen is mostly still. The encoder often searched the whole picture for moved content when nothing had moved; such a frame now takes it about a third of the CPU. Videos are about the same size as before, or around 10% larger when only a small part of the screen scrolls. Screens that scroll as a whole cost the same. (#120)

## 0.0.56

- `--video retain-on-failure` costs a passing test about as much as `--video off`. It used to draw and encode every frame and then delete the file. Frames are now kept in memory, and only a failed test's are made into a video, so closing the terminal of a failed test takes longer. (#119)

## 0.0.55

- File dialogs: `POSIX path of` a chosen folder inside `tell application "System Events"` has no `/` at its end, like the real osascript's. (#117)

## 0.0.54

- File dialogs: an `osascript` script that chooses several files or folders and joins their paths in a `repeat with f in picked` loop is answered like the others, and prints what osascript prints. It used to be refused as unsupported. (#115)

## 0.0.53

- Regexes are matched by JavaScript itself everywhere: `toHaveText`, `waitForText`, `find`, `getByText`, and `--regex` in `testingterm wait` and `find`. Lookaheads, lookbehinds, backreferences and the `v` flag used to be rejected by the engine, and `toHaveText` reported that at once as text missing from the screen. The CLI's `--regex` takes JavaScript syntax too, and flags still go at its start, like `(?i)` or `(?mu)`. (#113)
- In `find`, `getByText` and `testingterm find --regex`, a line ends at the last cell the program wrote, so `$` matches there. It used to match only at the right edge of the grid, and a pattern could match the empty cells after the text.
- `toHaveText` and `toBeVisible` pass on errors that aren't about the screen, like a terminal that was already closed, instead of saying the text wasn't there.

## 0.0.52

- `term.setOutputDelay(ms)` puts the terminal behind: the program's output is read at once but applied `ms` later, in order, along with the modes it sets and the replies to its queries. Input is not delayed and is encoded with the modes applied so far. A test can now catch a program that quits on ctrl+c and leaves the key's release to the shell (with `keyDown()` and `keyUp()`), query timeouts at startup, and replies that arrive too late. `0` catches up, and `launch({ outputDelay: 200 })` starts behind. CLI: `testingterm output-delay <ms>`, `testingterm new --output-delay <ms>`. (#111)

## 0.0.51

- `term.keyDown("ctrl+c")` and `term.keyUp("ctrl+c")` hold a key and release it later, so a test can check what happens in between: a program that quits before its key is released, push-to-talk, key-hold shortcuts. Modifiers go down first and come up last, as events of their own, and a release is encoded with the modes in effect when it is sent, so a program that has turned kitty event reporting off gets nothing. A modifier can be held alone, and applies to `press()` and the mouse until it is released. CLI: `testingterm press <key> --down` and `--up`. (#109)
- `press("shift+1")` types `!`, and the same for the other digits and punctuation, as on a US keyboard. It typed `1`.

## 0.0.50

- Input methods. `term.compose("にほんご")` stands in for a Japanese, Chinese or Korean input method (or a dead key) in the middle of composing, so a test can check what people who type those languages see. The terminal draws the uncommitted text underlined at the cursor, exactly where Ghostty does: at the cursor even when it is hidden, shifted left at the right edge, over the cells beneath, with no cursor drawn. Screenshots, `pixels()`, videos and the headed window show it. `screen().composition` gives `{ text, col, row, width }`, and the text is never part of `text()` or locators. (#107)
- While composing, keys go through Ghostty's key encoder with its composing flag, so `press("Enter")` sends nothing, as in Ghostty, and a test can catch a program that submits a half-finished word. `type()` commits the composition and sends its text as committed text (plain UTF-8 even in kitty's report-all mode, like Ghostty), and `compose("")` ends it. `paste()` and mouse input pass through unchanged. CLI: `testingterm compose <text>`, `testingterm compose --end`, and `testingterm screen` shows the composition.

## 0.0.49

- The terminal now writes to the program the way the terminal it imitates does. Ghostty sends everything, typed keys, pastes, OSC 52 and OSC 5522 clipboard replies, answers to queries and mouse reports, in 64-byte writes, so `full` does too: a 2.6 MB kitty clipboard reply reaches a program in about 41,000 reads instead of 2,600, the same as in Ghostty, and a program that does work per read is as slow in a test as it is for users. Big pastes and clipboard replies take longer than before for the same reason (a 2.6 MB reply about 0.2 s instead of 0.13 s on a Mac mini; a test that waits for a 5 MB reply needs about a second). A bracketed paste's start and end markers are now their own writes, apart from the text, as Ghostty sends them. (#105)
- New `writeSize` capability: the most bytes per write() to the program. `64` in `full`, `128` in `xterm` (xterm's own limit), `16384` in `tmux` (libevent's), and `0`, whole writes as before, in `apple-terminal`, `basic` and `dumb`. `capabilities: { writeSize: 0 }` or `testingterm new --write-size 0` brings back the old behavior.

## 0.0.48

- An osascript file dialog wrapped in a `tell` block whatever it targets now comes to the test: `tell application (path to frontmost application as text)`, `tell (path to frontmost application)`, `tell application id "..."`, `tell app ...`, and the one-line `tell ... to ...` form, with `activate` before the dialog. Scripts read from a script file (also a compiled one) or standard input are answered too, not only `-e`. (#103)
- A file dialog the stand-in can't answer no longer opens on the desktop. `choose file name` and any `choose file` / `choose folder` script it can't follow, an option like `-s`, `zenity --file-selection --save` or an unknown zenity option, and kdialog's save and URL dialogs exit 1 with `testingterm: unsupported ...` naming the part, and the next `fileDialog()` (or `testingterm dialog`) fails with that message. Calls without a file dialog still go to the real tool.

## 0.0.47

- File dialogs. Like its clipboard, each terminal now stands in for the system's open-file and choose-folder dialogs, so a test can drive the step a user sees and a video shows it. A program that runs `osascript` with a `choose file` or `choose folder` script, `zenity --file-selection`, or `kdialog --getopenfilename` / `--getexistingdirectory` gets the terminal's dialog instead of a desktop window. `term.fileDialog()` waits for one and reports its `kind`, `tool`, `types`, `multiple`, `prompt` and `folder`; `choose(paths)` and `cancel()` answer it, and the program gets exactly what the real tool prints. Every other call to those tools goes to the real one. CLI: `testingterm dialog`, `dialog choose <path...>`, `dialog cancel`.
- Videos and the headed window draw the dialog, a macOS-style sheet for osascript and a GTK-style dialog for zenity and kdialog, and play `choose()` out: the file's folder, the chosen rows, the button press. Screenshots and `pixels()` stay a picture of the terminal alone.
- Programs see `TESTINGTERM_FILE_PICKER`, the folder of the stand-ins (also first on their `PATH`), so an app that runs `/usr/bin/osascript` by its full path can switch to `$TESTINGTERM_FILE_PICKER/osascript`.

## 0.0.46

- Profiles measure the terminal too. A `terminal` counter track sits next to `program`: the CPU, memory, wakeups and energy of the terminal's own engine process (the `pid` in `info()`), read with the same 50ms sampling as the program and kept going after the program exits. `metadata.summary.terminal` has its averages, and `testingterm profile stop` prints them on a line of their own. A program that draws with kitty graphics can now see what the terminal pays to take its frames in, not just what the program pays to send them.
- Each chunk of program output is now an `output` span lasting as long as the terminal took to take it in, with `parse_ms`, the time in libghostty's VT parser (which also decodes and stores kitty images). `metadata.summary.terminal` adds `output_batches`, `output_ms` and `parse_ms`. Before, `output` was an instant with only its size.
- A recording's `video frame` spans now measure the render itself, on a new "video rendering" track. Before, they timed only handing the screen to the render thread; that part is now a `video snapshot` span on the "rendering" track. The docs no longer say a profile records render times on its own: nothing is rendered unless a screenshot, a pixel read or a recording asks for it, so start a recording during the profile to measure rendering.

## 0.0.45

- The CLI no longer crashes with a `write ENOTCONN` stack trace when its output is a socket whose reader went away. On macOS, Node's piped stdio (`spawn(..., { stdio: "pipe" })`) is a socketpair, and a write that races the reader's close can fail with `ENOTCONN` instead of `EPIPE`. `ENOTCONN` and `ECONNRESET` on stdout or stderr now end the CLI like `EPIPE` does: quietly, with exit status 141, after `run`'s terminals have written their videos and profiles.

## 0.0.44

- `click(point, { count: 2 })`, `dblclick`, `getByText(...).dblclick()` and `testingterm click --double` are real double clicks. Every click of the sequence used to go to the program in one write, so it read press, release, press, release as one chunk, and an app that handles a double click per read, or does work between the first release and the second press, never saw one. Each click is now its own press and release, and the next click is pressed 50ms after the last release, well inside any double-click interval; when the engine is busy (rendering a video frame, say) and writes an event late, the next one still waits its full gap. `click` resolves once the last release is sent, so a double click takes about 60ms where it used to resolve at once.
- Every mouse event is its own write, the way a real terminal delivers them: a click's press and release go 5ms apart (a single click resolves about 5ms later than before), and `wheel(lines)` sends the program one notch per line, 5ms apart, instead of all lines in one write; `scroll(lines)` still moves the terminal's history at once. A videoed click draws its ripple on each press.
- A client that leaves in the middle of a multi-click (Ctrl-C on the CLI, or a closed terminal) has its unsent clicks dropped; if a press went out without its release, the button is released, as for a drag cut short.

## 0.0.43

- Program status (OSC 7501, the [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)), so a test can check what a program tells the terminal it is doing: working, blocked on a permission prompt, done. Programs built on pixel send it with `root.setStatus`. Every terminal records the reports the way upstream libghostty-vt parses them and keeps one record per id: a report replaces its record, `state=clear` removes a record and everything beneath it, a record without `app` shows its nearest ancestor's, the program's exit or a new shell prompt drops `working` and `blocked` records, a full reset drops all, and past 256 records the least recently updated goes.
- `expect(term).toHaveStatus({ state: "blocked", kind: "permission" })` waits until a record has those fields (`id` left out means the root record; `.not` works), and wakes on each report like the other assertions. `term.status()` returns the records as `{ id, state, kind, progress, app, title, msg }` with `title` and `msg` decoded, and `term.statusReports()` every report with when it arrived and whether it was accepted, cleared or ignored, and why (no state or an unknown one, a bad id, bad base64, a broken size limit). CLI: `testingterm status [--json] [--reports]`.
- New `programStatus` capability (`--disable program-status`): answers the protocol's support query, `OSC 7501 ; ?`. On in `full`, off in the other presets.

## 0.0.42

- The kitty clipboard protocol (OSC 5522), so image paste can be tested. A program that asks `CSI ? 5522 $ p` learns the terminal supports it, and can list the clipboard's MIME types, read their bytes and write any MIME type. New `kittyClipboard` capability (`--disable kitty-clipboard` / `--enable kitty-clipboard`), on in `full` like Ghostty 1.4, off in the other presets.
- The clipboard holds any MIME type: `term.setClipboard({ "image/png": png, "text/plain": "shot.png" })` (a string is still text/plain), `term.clipboardData()` returns every type including what the program wrote with OSC 5522, and `term.clipboard()` / `toHaveClipboard` keep reading the text. CLI: `testingterm clipboard --mime image/png --file shot.png` (repeatable), `--mime <type> --out <path>` and `--list`.
- `term.paste()` with no text (CLI: `testingterm paste`) presses the paste shortcut: a program that turned on kitty paste events (mode 5522) gets a paste event listing the clipboard's types with a one-time password it reads them with; any other program gets the clipboard's text, bracketed when it asked, or nothing. `screen().pasteEvents` says whether mode 5522 is on. `term.paste(text)` is unchanged: it pastes the text, as kitty and Ghostty do for text that doesn't come from the clipboard. Under `full`, a program that turns on mode 5522 now gets a paste event from `paste()` instead of bracketed paste, like it would in Ghostty.
- A request for just the list of types, and a read after a paste event, are always answered; other OSC 5522 data reads are answered with `clipboardRead: true` and get `EPERM` without it. Writes follow the `clipboard` capability (`EPERM` when off). The primary selection gets `ENOSYS`. OSC 52 is unchanged: a query without `clipboardRead` still gets no reply.
- Writes to the program no longer hold up the terminal. The engine writes what the pty takes at once and a separate thread writes the rest, in order with input, so reads, screenshots and other requests keep being answered while a program that isn't reading has a reply waiting (a 5 MB image is about 1,700 OSC 5522 packets). A long `paste(text)` to a program that isn't reading no longer blocks the engine either.

## 0.0.41

- On Linux, a profile of a program that keeps every CPU busy now counts all of its CPU. Linux counts CPU in 10ms ticks, so a 50ms sample can read more than the CPUs could do in 50ms; the profile caps each sample at that, and the part over the cap used to be dropped, about 1% of the CPU on a 2-CPU machine. That part now counts in the next reading, so the profile's total matches what the kernel reports (`times`, `wait4`) within a tick, and the `program` track and each process's own track stay consistent.

## 0.0.40

- A profile counts the program's CPU, wakeups and energy right up to its exit. Before, whatever the program did after the last 50ms sample was lost once it exited, because the process was gone by the time the profile looked again: a CLI that ran for less than 50ms under `launch([...], { profile: true })` could show no CPU at all. The engine now reads the program once more after it exits and before it reaps it, and that reading is the last point on the `program` track and on the program's own track, at the exit time. A `stopProfile()` that lands after the exit but before the engine handled it ends at the same reading.

## 0.0.39

- The CLI no longer crashes with an `EPIPE` stack trace when its output is piped into something that stops reading early, like `testingterm run tests/ | head -1` or `testingterm scrollback | grep -m 1 error`. When the reader goes away, every command now stops quietly with exit status 141 (128 + SIGPIPE, what a shell reports for other Unix tools), and nothing is written to stderr. `run` then closes the terminals its tests started (no new ones start) and waits for them to write their videos and profiles before it exits, so a recording in progress is a playable MP4.

## 0.0.38

- `testingterm close` deletes the terminal's engine log (`<state dir>/logs/<id>.log`). Before, every `testingterm new` left a log behind for good, so agents that start and close terminals in a loop filled the state folder. A terminal that crashed, was killed, or didn't answer `close` keeps its log so you can still see why it stopped; `testingterm new` deletes such a log a day after the terminal was found gone, once the folder holds more than 16 logs.
- `testingterm new` stops the engine when it gives up on it. An engine that didn't say it was listening within 5 seconds was left running with nobody to close it, and could still open its socket later. `new` now sends it SIGTERM, then SIGKILL after a second, removes its socket, and fails with `the terminal did not start within 5 seconds: <the engine's last error>`.

## 0.0.37

- A profile reads the program's process tree when it stops, so its CPU, wakeups and energy run right up to the stop. Before, `stopProfile()`, `testingterm profile stop` and the profile written on close left out whatever ran after the last 50ms sample: a burst shorter than one sample right before the stop counted as no CPU at all. The reading at the stop is the last point on the `program` track and on each process's track. A profile started at launch (`profile: true`, `--profile`) also takes its first reading as the program starts instead of after the engine's first pass over its output, so the program's startup counts.

## 0.0.36

- Releases ride out a slow npm CDN and brief GitHub or R2 outages without a re-run. The wait for every engine tarball to download before `testingterm` is published is now 30 minutes instead of 15. Uploads to R2 and the `gh release view`/`create`/`upload`/`edit` calls are retried with the same backoff as `npm publish` (up to 8 tries over about 5 minutes) when they fail with a 5xx, a 429 or a dropped connection, and fail at once on anything else. A `gh release view` that fails that way no longer falls through to creating the release, and a GitHub release that is already published but is missing a tarball (or has one half uploaded) gets it uploaded. Provenance, permissions and credentials are unchanged.

## 0.0.35

- `testingterm run file -- args` gives the file its arguments the way `node file args` does: inside the file, `process.argv` is `[node, <the file's absolute path>, ...args]`. `run` used to leave the CLI's own `process.argv` in place (`[node, <testingterm's main.js>, "run", "file", "--", ...args]`), so a script that read `process.argv.slice(2)` got `"run"` and its own path, and could write over itself. Every file run gets the same arguments; testingterm's options never appear in them. When several files run at once, each sees its own path in `process.argv[1]` while its own code runs, tests and callbacks included, and in its own `import { argv } from "node:process"`. A file given through a symlink sees the symlink's path, as with `node`. With `-e`, `process.argv[1]` is the temporary file holding the code.
- `--help`, `-h` and `--id` after `--` belong to the program or script, not to testingterm: `testingterm run script.mjs -- --help` passes `--help` to the script, and `testingterm new -- mycli --help` starts `mycli --help` instead of printing `new`'s help.

## 0.0.34

- `testingterm run` no longer reports a file as passing when tests it declared never ran. `run` collects a file's tests when the file finishes loading, so a `test()` called later (from a `setTimeout`, a `.then()`, an event handler, or inside another test) was silently dropped, and a file whose only tests were declared that way showed as `✓ passed` with nothing run. Such a file now fails with `1 test never ran: "<name>". test() was called after <file> finished loading (in a callback, or inside another test). Call test() at the top level of the test file, or in a helper the file calls at its top level.` A test that can't be traced to any file fails the run as `tests without a file`, and one declared after the run has printed its summary makes `run` exit 1 with the same message on stderr. A late `test.skip`, a late test `--grep` leaves out, or a late plain test in a file with `test.only` is not counted, since it would not have run anyway. Tests a test file declares for another test file it imports are still that file's, whichever runs first. A file without tests that declares none stays a passing script.

## 0.0.33

- `verify` tells the agent the right line again. Its excerpt of the code that called `verify` skipped every stack frame under testingterm's package folder by plain prefix, so a test file inside a package named `testingterm`, or in a folder like `testingterm-foo` next to it, got an excerpt of the wrong file (often a Node internal such as `/process/task_queues:103`) or none at all. The excerpt and the runner's choice of which file a `test()` belongs to now come from one place: inside `testingterm run`, the outermost line in a test file `run` was given (the test file's line even when a helper module calls `verify`); otherwise the nearest line outside testingterm's own `src/` and `dist/` folders.

## 0.0.32

- `type(text, { delay })` and `testingterm type --delay` wait between characters, not after the last one. The engine used to hold every later input for one more delay after the last character, so `type --delay 600000 a` replied at once and then held every other command's input for 10 minutes, and a smaller delay added itself to whatever input came next. Input that follows now goes after the usual 5ms gap, or the 60ms gap if the last character was a lone ESC. `press`, `paste`, clicks and drags already ended on the 5ms gap; the engine now ends every request that sends input on it. To give a program time after the last character (a debounced search, say), wait for what it does next, like `waitForText`, rather than relying on the delay.

## 0.0.31

- When the engine exits, every request still waiting fails with what the engine wrote to stderr before it exited. An engine that failed at startup (like `launch(..., { fontSize: 200 })`) could fail the first request with `the terminal is closed` instead of `the terminal stopped: font size must be a number of points from 4 to 96, got 200`, because its exit could be seen before its stderr was read; this happened now and then on busy Linux machines. Waiting requests now fail only once stderr and stdout are read to the end, so the reason is always there, and a reply the engine wrote just before exiting (like the one to `close()`, which carries the video path) is no longer lost either.
- A CLI command whose terminal's engine crashes while the command waits now fails with the engine's own error (`testingterm press: the terminal stopped: ...`, read from the terminal's log) instead of `the terminal is closed`. A panic shows its message, not the backtrace or hint Rust prints after it.

## 0.0.30

- `expect(term)` and locator assertions resolve on the first presented frame that satisfies them instead of polling every 30ms. `toHaveScreen`, `toHaveTitle`, `toHaveClipboard`, `toHaveCursorAt`, `toHaveColorAt`, `toHaveResumeRecord`, `.not.toHaveText`, `toHaveCount`, `toBeVisible` and the waits in `box()`, `click()`, `hover()` and `waitFor()` used to add up to 30ms after the screen was already right (15ms on average). They now resolve under a millisecond after the frame (median 0.6–0.8ms, was 13–19ms), so a test making 120 assertions on a program that redraws 5–25ms after each key takes 2.1s instead of 3.7s. A screen that is up for only 10ms while an assertion waits for it, which polling caught 2 to 7 times in 10, is now seen every time.
- The engine keeps a version of everything a test can read: the presented frame, the title, the clipboard, the resume record and whether the program exited. Any read can ask to be answered only once that version has moved past one it already saw, so an assertion checks once per change, and a title or clipboard change wakes it without a new frame. These reads, and `waitForText`, regex and `waitForGone` waits, are checked as each frame is presented rather than once per batch of output, so a program that draws two synchronized frames in one write no longer hides the first from them.
- Once the program has exited, a screen assertion or locator that hasn't passed fails right away (a locator says it `did not appear before the program exited`) instead of waiting out its timeout. `waitForGone` does the same, like `waitForText` already did.
- `getByText(text, { exact: true })` finds whole words next to wide characters. It used to compare the wrong characters on a line with CJK text or emoji before the match, and missed matches there.
- `testingterm new` connects as soon as the engine is listening, instead of retrying the socket every 3ms.

## 0.0.29

- The pointer in videos and the headed window is drawn where the mouse input went. A `click`, `move` or `drag` aimed past the grid (a cell beyond the last column or row, a point in the margin, or a drag target that no longer exists after `setFontSize` zooms in) already sent the nearest edge cell to the program, but the pointer was drawn at the requested spot, outside the window or not at all. The point is now moved onto the grid once and that same point is used for the report, the pointer and the click ripple. When `resize` or `setFontSize` shrinks the grid under the pointer, the pointer moves to the new edge cell, which is where a drag cut short afterwards releases.

## 0.0.28

- The key caption in videos and the headed window stays inside the frame. A long `type()` string used to be cut to its first 48 characters and drawn past the left edge of a narrow frame, so its start and end were both missing. The caption is now fitted to the frame's width when each frame is drawn (so it is right after `resize` and `setFontSize` too), keeps its `type` label, and shortens the text from the front with `…` so the latest characters stay visible. `press` and `paste` captions are fitted the same way.
- Captions are measured in grapheme clusters, so wide characters (CJK, emoji) take two cells and accents typed as combining marks stay on their letter. Tabs, escapes and other control characters typed with `type()` show as symbols (`⇥`, `⎋`, `␃`) instead of a blank.

## 0.0.27

- Videos of busy screens keep their frames. The H.264 encoder now splits each frame into one slice per core (up to 4) and encodes the slices in parallel, and frames are converted to YUV about 4x faster. On an idle Apple M4, a frame where the whole screen changed now takes 17ms instead of 38ms at the default 100x30, and 27ms instead of 58ms at 120x40, so a 30fps recording of a full-screen redraw at 120x40 drops no frames (it dropped 64 of 151 in 5 seconds). 60fps recordings and 200x60 terminals get about twice as many frames as before, and `stopRecording()` returns sooner because the frame it waits for encodes faster. Text in videos is as sharp as before; files are about 5% larger per frame.
- The Linux x64 and Intel Mac engines now include openh264's x86 assembly. The release build had no `nasm`, so the encoder silently fell back to C, which takes about twice as long. On a 4-core Linux x64 machine, a full-screen 120x40 frame now encodes in 25ms instead of 93ms.

## 0.0.26

- Releases no longer stop halfway when npm's provenance signing or the registry has a brief outage. `npm publish` is retried with backoff (up to 8 tries over about 5 minutes) when it fails with a transparency log error, a 5xx, or a network error, and fails at once on anything else. Provenance is still attached to every package.
- Re-running a failed release continues where it stopped: packages the registry already has are skipped (asked of the registry directly, past npm's CDN cache, and a "cannot publish over previously staged version" answer counts as published), and the installer tarballs are reused instead of failing with "already published".
- `testingterm` itself is published only after every engine package downloads from the registry, so a new version no longer goes live while npm still answers 404 for its engine.

## 0.0.25

- `testingterm run` finds every test a file declares. It used to decide which file a `test()` belonged to from the call's stack trace, so tests declared through a helper module (`export function showsHelp(cmd) { test(...) }`) and test files inside a package named `testingterm` were silently dropped, and the file was reported as a passing script with no tests. A test now belongs to the test file whose top level declared it, directly or through helpers, and a test file that another test file imports keeps its own tests.
- Every copy of testingterm (0.0.25 or later) in a process shares one runner. A copy loaded by a path import of another install used to keep its own test registry, so its tests never ran; now its tests run, its `expect()` works on the runner's terminals, and the CLI's `--video`, `--timeout` and other settings apply to its terminals.
- When `import "testingterm"` would load a different version than the CLI running the tests (a curl or global CLI next to a project's own install), `run` prints one line after the tests naming both versions and paths. The tests still run with the CLI's copy, as before.

## 0.0.24

- Stopping a `testingterm drag` (Ctrl-C, or killing the process that sent it) now stops the drag. The engine used to keep sending the rest of the moves with the button held, for up to the 10 minutes a `--duration` allows, and every later `press`, `type` or `click` on that terminal waited behind them. Now, when a client disconnects, the input it queued that was not sent yet is dropped (a drag, `type --delay`, anything), a drag that was cut short releases its button where the pointer is, and input from other clients moves up and is sent right away. Input already sent stays sent. Closing a terminal mid-drag, or a library test that ends mid-drag, drops the queued input the same way and sends the release before the program is hung up. A drag whose move fails to send partway through also releases its button now, and the input behind it moves up instead of waiting out the rest of the drag.

## 0.0.23

- A `drag` between `{ col, row }` points now ends on the cell it was given when `setFontSize` changes the cell size while it runs. It used to turn both points into pixels when it was queued, so after a zoom the remaining moves and the release landed on other cells. Each move and the release are now placed when they are sent, like every other mouse request: cell points use the cell size at that moment and pixel points stay where they are.

## 0.0.22

- An npm install that silently skipped the engine package now works anyway. npm treats `@zenbu-labs/testingterm-<platform>` as an optional dependency and drops it without an error when its download fails, which happens for a few minutes after every release. The first time testingterm needs the engine and can't find it, it downloads that exact version from the npm registry (or `npm_config_registry`), verifies it against the registry's sha512 integrity, and caches it under `~/.local/state/testingterm/engines/`. When that fails too, the error says the install is incomplete and gives the command that fixes it, `npm install testingterm@<version>`, instead of the old "build it with: pnpm engine".

## 0.0.21

- A trivial `testingterm run` (launch, wait for text, screenshot) takes about 37ms on an M4 Mac mini, and 17ms of that is node starting. The ~110ms measured before came from agent sessions, which macOS runs at background priority, where every process, `node -e ''` included, is about 5x slower. Screenshots convert pixels for the PNG faster, and CLI commands no longer load the help text unless they print it.

## 0.0.20

- Waits, screen reads, screenshots, `pixels()`, video frames and the headed window see the screen the terminal presented, like a real terminal. While a program has a synchronized update (mode 2026) open they see the frame from before it, and the new frame once the update ends, so `waitForText` no longer resolves on text written at the start of an update while the rest of the screen is still being drawn, and a screenshot taken right after shows the complete frame. An update the program leaves open is shown after 1 second, as in Ghostty, or as soon as the program's output ends, and waits resolve then without more output. `waitForStable` doesn't resolve while an update is open. `frames()` records exactly these presented frames, as before. The title, modes, clipboard and `scrollback()` are not held back; `{ scrollback: true }` waits check once the update is shown.

## 0.0.19

- Recording no longer delays input or output. Video frames are rendered and encoded on their own threads, and when the encoder falls behind (a busy machine, a large terminal, a screen that changes every frame) the video drops frames and shows the previous one longer instead of making the terminal wait. Before, a full-screen redraw recorded with `--video on` could hold each `wheel`, `press` or `type` for hundreds of milliseconds, more than a second under load; now input takes as long with recording on as off. `stopRecording()` returns `droppedFrames`, and `testingterm record stop` prints it. Stopping a recording still waits for the encoder to finish the file.

## 0.0.18

- Any number of recordings can run at once, each with its own path and fps. A test run with `--video on` or `--video retain-on-failure`, or a terminal launched with `record: true`, can take a `startRecording({ fps: 60 })` clip without the "already recording … stop that recording first" error. When several recordings take a frame at the same moment the terminal renders it once and they share it, and frames are taken on one clock, so a 30fps video next to a 60fps clip costs no extra renders. Starting a second recording to the same file is still an error, even when the path goes through a symlinked folder.
- `startRecording()` returns `{ path }` instead of the path string. `stopRecording(path?)` stops that recording, or the latest one `startRecording` started. It never stops the video recorded from launch, which finishes when the terminal closes; with nothing else running it fails with "no recording to stop". `close()` finishes recordings that are still running.
- A video never has more frames than its fps allows, so long 60fps recordings of a busy screen no longer run ahead of real time, and `durationMs` is the video's length.
- `info()` reports `recordings` (every path being recorded) instead of `recording`, and the `term.recording` getter is gone.
- CLI: `testingterm record stop [file]`; `record stop` without a file never stops the `new --record` video, and `close` prints every video it finished.

## 0.0.17

- `term.processes()` returns the program and all its live descendants as `{ pid, ppid, name }`, the program first, so a test can attach its own profiler (`sample`, `perf`) to the right process, like the child a launcher starts, instead of finding it by name with `ps` or `pgrep`, which can pick up another test's exiting process. `name` is the executable's name on macOS and Linux alike (`node`, not the `node-MainThread` thread name Linux reports), processes that exited but weren't reaped yet are left out, and it returns `[]` once the program has exited. CLI: `testingterm processes [--json]`, with control characters in names shown as `\xNN`.
- On Linux, profile tracks are named after the executable too.
- `info().programPid`, the program's process id, is now documented. It is `null`, and `processes()` returns `[]`, from the moment the program is reaped, and `term.signal()` / `testingterm signal` then fail with "the program has exited" instead of signaling a pid the system may have given to another process. Profiles stop sampling at the same moment.
- `testingterm ls` shows the engine's pid and the pid the program started with.

## 0.0.16

- Profiles measure the program's whole process tree: the `program` counter track sums CPU and memory over the process testingterm started and all its descendants, found again at each 50ms sample, so a launcher whose work happens in a child (node starting Electron, for example) no longer shows ~0% while it's busy. A process that joins the tree late counts from when it joined, a reused pid counts as a new process, and children that finish between samples are counted through the process that waited for them, so a launcher running many short jobs doesn't look idle. Each process also gets its own counter track, named like `node (pid 4242)`, for up to 32 processes.
- On macOS profiles also record `interrupt_wakeups_per_s`, `pkg_idle_wakeups_per_s` and, on Apple silicon with macOS 14 and later, `energy_mw` (milliwatts), for the tree and for each process. Linux has no such counters and leaves them out; Intel Macs leave out `energy_mw`.
- The trace's `metadata.summary.program` has the averages over the profile (`cpu_percent`, `rss_mb`, `max_rss_mb`, the wakeup rates, `energy_mw`, `samples`), and `testingterm profile stop` prints them. Time after the program exited counts as zero usage.

## 0.0.15

- `term.setVisible(false)` hides the terminal for programs that use visibility reports (mode 2033): they get `CSI ? 999 ; 2 n`, and `CSI ? 999 ; 1 n` again on `setVisible(true)`. Every visibility answer follows it: the report sent when the program turns the mode on, `CSI ? 998 n` queries, and change reports, which go out only while the mode is on and the state changed. `launch({ visible: false })` starts hidden, like a background tab that was never shown. Hiding only changes the reports; rendering, screenshots, recordings and focus stay the same. `info()` reports `visible` and `screen()` has `visibilityReports`. CLI: `testingterm visibility <visible|hidden>` and `testingterm new --hidden`.

## 0.0.14

- `term.setFontSize(points)` changes the font size mid-session like cmd+plus/minus: the window keeps its pixel size, the cells get bigger or smaller, and the grid is recomputed to fit, with the leftover pixels as margin. The program gets `SIGWINCH` with the new cols/rows and cell pixel size (`TIOCGWINSZ`, `CSI 14t`/`16t`), so pixel-drawing programs run their zoom path, which `resize()` never did since it keeps the cell size. Screenshots, `pixels()`, videos and the headed window keep their size; clicks, `find()` and kitty graphics use the new cells, and a click in the margin lands on the nearest cell. It returns `{ cols, rows, cellWidth, cellHeight }` and takes 4 to 96 points (the launch font size is 13 unless set). `launch({ fontSize })` and the size synced from Ghostty are checked against the same range. A later `resize()` sizes the window to the grid again. CLI: `testingterm font-size <points> [--json]`.

## 0.0.13

- `term.drag(from, to, { steps, duration })` takes a `duration` in ms that spreads the `steps` moves evenly over it, like a person dragging, so apps that do work on each pointer event see paced input instead of one burst. Without it the moves go 5ms apart as before; a `duration` shorter than `steps` × 5ms sends them faster than that. The engine times the moves, so the gaps don't depend on request round trips, and the drag is one request that shows up as a step. `drag` also takes `button` and `modifiers`. CLI: `testingterm drag ... --steps <n> --duration <ms>`.
- Input still queued when the program exits (a timed `drag`, `type` with a `delay`, several keys) is dropped instead of written to the closed terminal. A request that got some of its input to the program still resolves; one that got none fails with the same "program has exited" error a new request gets.
- `steps` goes up to 10000 and `duration` up to 600000 ms (10 minutes); `type`'s `delay` is capped at 600000 ms too, and `click` count, `press` count and `wheel` lines at 1000. Unknown mouse buttons and modifiers are errors. A request whose input fails to encode stops there and fails. Input written right after a bare ESC waits 60ms whichever request it comes from, so it isn't read as alt+key. Input queued behind a timed drag (mouse requests, `type`, `press`, `paste`) is encoded, captioned and profiled when it is sent, not when it is queued, so it sees the modes the program set in the meantime, like bracketed paste.
- On Linux, a program killed by a signal reports its name (`SIGINT`, `SIGTERM`, ...) in `waitForExit()`, `toHaveExited({ signal })` and the exit event, like on macOS, instead of a description like `Interrupt`.

## 0.0.12

- `term.frames(action, { pixels, maxFrames })` returns every frame the terminal presented while `action` ran: the screen when each synchronized update (mode 2026) ends and after each batch of output outside one, with identical frames left out. A one-frame glitch is caught every time instead of only when a check happens to land on it. `pixels` renders each frame when it is captured, for `frame.pixels()`. CLI: `testingterm frames start [--max <n>]` and `testingterm frames stop [--json]`.

## 0.0.11

- XTVERSION (`CSI > q`) answers like the terminal testingterm imitates: `ghostty <version>` by default (the vendored libghostty-vt version, now `1.3.2-dev`), `XTerm(414)` with the `xterm` preset, `tmux 3.8` with `tmux`, and no answer with `apple-terminal`, `basic` and `dumb`. It used to answer a bare `libghostty`, so programs that pick their fast paths by terminal saw an unknown terminal.
- New `xtversion` capability (`testingterm new --xtversion <reply>`) sets the answer; `""` means no answer.

## 0.0.10

- OSC 7577 (Program Resume Protocol, rev 0.6) behind the new `programResume` capability (`--enable program-resume`): the program gets a fresh `OSC7577_TOKEN`, and testingterm checks its reports like the spec says (mac, 60 second time window, strict parsing, pid). `term.resumeRecord()` and `term.resumeReports()` show what it reported and what the terminal did with each report, and `expect(term).toHaveResumeRecord({ argv, cwd })` waits for a record.
- `term.resume()` closes the terminal the way a terminal quits (the record is kept) and starts the recorded command in a new terminal with the same options, reusing an isolated `HOME`. CLI: `testingterm resume-record [--reports]` and `testingterm resume`.
- Programs never see an `OSC7577_TOKEN` from testingterm's own environment, so a test run inside a terminal that supports the protocol doesn't hand its token to the program under test.

## 0.0.9

- `testingterm run` expands quoted globs (`"tests/**/*.test.mjs"`) and runs directories (every `*.test.*` / `*.spec.*` file inside, skipping `node_modules` and hidden folders), so npm scripts work the same in every shell. A pattern that matches nothing is a clear error.

## 0.0.8

- `expect(term).toHaveColorAt(point, "#rrggbb", { tolerance })` waits until a pixel (screenshot pixels or a cell's center) has a color, within `tolerance` per channel. `.not` waits for a color to go away.

## 0.0.7

- In-memory clipboard per terminal: `term.clipboard()` returns what the program last copied with OSC 52, `expect(term).toHaveClipboard(text)` waits for a copy, and `term.setClipboard(text)` sets what reads return. CLI: `testingterm clipboard [text]`. The system clipboard is never touched.
- New `clipboardRead` capability (`--enable clipboard-read`): answers OSC 52 read queries. Off by default.
- OSC 52 writes to any target (`c`, `p`, `s`, ...) go to that one clipboard.

## 0.0.6

- Color scheme reports: `CSI ? 996 n` is answered with dark or light from the theme, and `setTheme` / `testingterm theme` send `CSI ? 997 ; 1|2 n` to programs that turned on mode 2031 when the switch changes between dark and light.

## 0.0.5

- Kitty unicode placeholder cells (U+10EEEE) draw blank, like in Ghostty and kitty, instead of as missing-glyph boxes under transparent pixels or before the image arrives.
- Images shown with unicode placeholders keep their aspect ratio and are centered in their cells, like in Ghostty and kitty, instead of being stretched.

## 0.0.4

- `term.pixels({ region, cursor })` returns the rendered frame, or a region of it, as raw RGBA, with `at(x, y)` in screenshot coordinates. It replaces taking a screenshot and decoding the PNG.

## 0.0.3

- `waitForStable` / `wait --stable` count kitty graphics changes: an image redrawn with new pixels, moved or removed is a screen change. Redrawing an identical image is not.

## 0.0.2

- npm releases are published by GitHub Actions through trusted publishing.
- The `testingterm` command is kept in the npm package on every npm version (`bin` path fix).

## 0.0.1

First release:

- Headless terminal engine on libghostty with CPU rendering, PNG screenshots, in process MP4 video and Chrome trace profiles.
- Library: `launch`, keys, typing, paste, mouse at pixels and cells, locators, retrying `expect`, waits, `test()`.
- CLI: `run`, step by step commands, `setup`, `upgrade`.
- Ghostty and Rex themes, `theme: "ghostty"` / `"rex"`, custom colors, `setTheme`.
- Terminal capabilities: presets and per feature switches.
- Experimental: `verify` with Claude Code or Codex, headed mode.
- curl installer for macOS and Linux, npm packages with per platform engines.
