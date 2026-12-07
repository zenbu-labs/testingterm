---
title: Terminal capabilities
description: Test how a program behaves in terminals that support less.
---
<!-- fixme: placeholder copy -->

Your users run your program in many terminals: Ghostty and kitty with every modern feature, Apple's Terminal with 256 colors, tmux, a CI log with no colors at all. `capabilities` lets one testingterm imitate them.

```js
launch("./my-tui", { capabilities: "apple-terminal" });
launch("./my-tui", { capabilities: { mouse: false, colors: 256 } });
launch("./my-tui", { capabilities: { preset: "tmux", kittyGraphics: true } });
```

## How it behaves

A disabled feature behaves like a terminal that doesn't have it:

- Requests to turn it on are ignored (for example the escape sequences that enable mouse reporting or the alternate screen).
- Queries for it are answered "not supported", so programs that detect features see the same thing they would in that terminal.
- Lower color depths are approximated the way real terminals do it: truecolor becomes the nearest of 256, or of the 16 ANSI colors, or no color at all.
- `TERM` and `COLORTERM` match: `COLORTERM=truecolor` only with truecolor, and `TERM` defaults to `xterm-256color`, `xterm` or `dumb` depending on colors.
- XTVERSION (`CSI > q`), the query programs use to ask which terminal they run in, gets the answer the imitated terminal gives, or no answer from terminals that don't implement it.

## Presets

| Preset | Imitates | XTVERSION answer |
| --- | --- | --- |
| `full` | Everything testingterm supports (default) | `ghostty 1.3.2-dev` |
| `xterm` | No kitty keyboard or graphics, no synchronized output | `XTerm(414)` |
| `apple-terminal` | 256 colors, no kitty protocols, no clipboard, links or synchronized output | none |
| `tmux` | `TERM=tmux-256color`, no kitty protocols | `tmux 3.8` |
| `basic` | `TERM=xterm`, 16 colors, few extras | none |
| `dumb` | `TERM=dumb`, no colors, no mouse, no alternate screen | none |

Presets are approximations of those terminals, good for catching programs that assume a feature exists. testingterm runs Ghostty's own terminal engine (libghostty-vt), so `full` answers XTVERSION like Ghostty, with the version of the engine it ships.

## Features

| Option | Default | Controls |
| --- | --- | --- |
| `colors` | `"truecolor"` | `"truecolor"`, `256`, `16`, `8` or `"none"` |
| `term` | from `colors` | The `TERM` value |
| `xtversion` | from the preset | The answer to XTVERSION (`CSI > q`), the text inside `DCS > \| ... ST`, like `"kitty(0.42.1)"`. `""` means no answer |
| `mouse` | `true` | Mouse reporting |
| `bracketedPaste` | `true` | Bracketed paste |
| `focusEvents` | `true` | Focus in and out reports |
| `synchronizedOutput` | `true` | Synchronized output (mode 2026) |
| `alternateScreen` | `true` | Full screen apps' alternate screen |
| `kittyKeyboard` | `true` | The kitty keyboard protocol |
| `kittyGraphics` | `true` | The kitty graphics protocol |
| `clipboard` | `true` | OSC 52 clipboard writes, to the terminal's own in-memory clipboard (`term.clipboard()`) |
| `clipboardRead` | `false` | Answer OSC 52 read queries with that clipboard. Off by default, as in terminals that refuse or ask before reads: queries get no reply |
| `programResume` | `false` | Act as an OSC 7577 terminal: give the program a token and keep its resume record. See [program resume](#program-resume-osc-7577) |
| `hyperlinks` | `true` | OSC 8 links |
| `title` | `true` | Setting the window title |
| `graphemes` | `true` | Grapheme clustering (mode 2027), which decides emoji widths |

## Program resume (OSC 7577)

The [Program Resume Protocol](https://www.superlogical.com/rex/docs/build/program-resume) lets a program tell the terminal which command brings it back after the terminal restarts. With `programResume: true`, testingterm is that terminal:

- The program gets a fresh, random `OSC7577_TOKEN` (32 characters). It is never logged, recorded or returned. Without the capability, the program gets no token at all, even if testingterm itself runs in a terminal that set one.
- Every report is checked the way the spec says: the mac against the token, a 60 second time window, reports older than the last accepted one for the same pid, strict parsing of every key, and whether the pid is a running process of yours. Reports up to 64 KiB with up to 1024 arguments are accepted.
- The terminal keeps one record, the last accepted report. `clear=1`, a rejected report, or the owner exiting while the terminal is open removes it. Closing the terminal keeps it, like a terminal that quits.
- The record is what the terminal holds when it closes. Reports the program sends after the hangup, for example in its SIGHUP handler, are not seen, as in a real terminal that has quit. Programs should report when their resume command changes, not on exit.

```js
test("comes back where it was", async ({ launch }) => {
  const term = launch(["./my-tui"], { isolate: true, capabilities: { programResume: true } });
  await term.press("j");
  await expect(term).toHaveResumeRecord({ argv: ["/usr/local/bin/my-tui", "--session", "1"] });

  const resumed = await term.resume();
  await expect(resumed).toHaveText("session 1");
  await resumed.press("q");
  await expect(resumed).not.toHaveResumeRecord();
});
```

`term.resumeReports()` lists every report with its verdict (`accepted`, `cleared`, `rejected` or `ignored`) and the reason, so a test can check that a program's reports are valid, not only that it reports. `term.resume()` starts the record's `argv` directly (no shell) in its working directory, with the same launch options and a new token. An isolated terminal keeps its `HOME`, because programs save their state there. It throws when there is no record, saying what happened to the last report, and when the working directory it would use no longer exists; it checks before closing, so the terminal stays open when it throws.

## Example: works without a mouse

```js
test("works without a mouse", async ({ launch }) => {
  const term = launch(["node", "app.mjs"], { capabilities: { mouse: false } });
  await expect(term).toHaveText("0 of 1 done");
  expect((await term.screen()).mouseTracking).toBe(false);
  await term.press("space");
  await expect(term).toHaveText("1 of 1 done");
});
```

## From the CLI

```sh
$ testingterm new --capabilities apple-terminal -- ./my-tui
$ testingterm new --disable mouse,kitty-keyboard --colors 16 -- ./my-tui
$ testingterm run tests/*.mjs --capabilities basic
```

`--enable` turns features back on after a preset, `--enable clipboard-read` answers clipboard reads, and `--enable program-resume` turns on OSC 7577 (`testingterm resume-record` and `testingterm resume`); `--term` sets `TERM`, and `--xtversion <reply>` sets the XTVERSION answer (`--xtversion ""` for none). `TESTINGTERM_CAPABILITIES` sets a default preset for every terminal.
