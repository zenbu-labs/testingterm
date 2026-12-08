---
title: Changelog
description: What changed in each version.
---
<!-- fixme: placeholder copy -->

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
