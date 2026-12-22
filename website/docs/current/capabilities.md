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
- Everything the terminal sends the program, typed keys, pastes, clipboard replies and answers to queries, goes to the pty in the imitated terminal's write size. Ghostty writes 64 bytes at a time, so in `full` a 2.6 MB clipboard reply reaches a program in about 41,000 reads, as it does in Ghostty, and code that does work per read is as slow as it is there. See [`writeSize`](#write-size).

## Presets

| Preset | Imitates | XTVERSION answer |
| --- | --- | --- |
| `full` | Everything testingterm supports (default) | `ghostty 1.3.2-dev` |
| `xterm` | No kitty keyboard, graphics or clipboard, no synchronized output | `XTerm(414)` |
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
| `kittyClipboard` | `true` in `full` | The kitty clipboard protocol (OSC 5522): programs list, read and write the clipboard by MIME type, and with mode 5522 on, `term.paste()` sends a paste event instead of bracketed paste. See [kitty clipboard](#kitty-clipboard-osc-5522). Off in the other presets |
| `programStatus` | `true` in `full` | Answers the OSC 7501 support query (`OSC 7501 ; ?`) with the states and kinds it accepts, so a program that asks before reporting its status learns it can. Reports are recorded in every terminal either way (`term.status()`). Off in the other presets |
| `programResume` | `false` | Act as an OSC 7577 terminal: give the program a token and keep its resume record. See [program resume](#program-resume-osc-7577) |
| `hyperlinks` | `true` | OSC 8 links |
| `title` | `true` | Setting the window title |
| `graphemes` | `true` | Grapheme clustering (mode 2027), which decides emoji widths |
| `writeSize` | `64` in `full` | The most bytes the terminal writes to the program in one write(). `0` writes everything at once. See [write size](#write-size) |

## Write size

A real terminal doesn't hand the pty a paste or a clipboard reply in one write. Ghostty copies what it sends into 64-byte buffers and makes one write() of each, so a program reading a big paste wakes up once per 64 bytes. testingterm does the same, from the same place every byte to the program goes through, so a program that is slow with many small reads is slow in tests too.

| Preset | `writeSize` | From |
| --- | --- | --- |
| `full` | `64` | Ghostty's `queueWrite` (`src/termio/Exec.zig`, 1.3 and 1.4) |
| `xterm` | `128` | xterm's `v_write` (`MAX_PTY_WRITE`, xterm 414) |
| `tmux` | `16384` | tmux's pane writes through libevent, at most 16 KB per write |
| `apple-terminal`, `basic`, `dumb` | `0` | Not known, so each write goes out whole |

Order is kept, and the terminal never waits for a program that stops reading: what the pty doesn't take at once is written on a background thread. testingterm only matches the size of the writes, not how long the real terminal takes between them: Ghostty spends about 20µs per write in its event loop on a Mac mini, so a 2.6 MB reply that a fast reader gets in about 0.2 s under testingterm took 0.85 to 1.2 s in Ghostty. `writeSize: 0` (or `--write-size 0`) brings back whole writes, which the macOS pty hands to a reader about 1 KB at a time.

## Kitty clipboard (OSC 5522)

Programs that run over ssh can't read the user's clipboard, so they ask the terminal for it with the [kitty clipboard protocol](https://sw.kovidgoyal.net/kitty/clipboard/): `CSI ? 5522 $ p` detects it, a read lists the clipboard's MIME types or fetches their bytes, and a write puts any MIME type on it. With mode 5522 on (`CSI ? 5522 h`), pressing the paste shortcut sends a [paste event](https://rockorager.dev/misc/bracketed-paste-mime/) listing the types, with a one-time password the program uses to read what it wants, instead of bracketed paste. testingterm plays the terminal's side against its in-memory clipboard, the way Ghostty 1.4 does:

```ts
const term = launch("./my-tui");
await term.setClipboard({ "image/png": fs.readFileSync("shot.png"), "text/plain": "shot.png" });
await term.paste();                        // a paste event when the program turned on mode 5522
await term.waitForText("attached shot.png");
const copied = await term.clipboardData(); // { "image/png": Uint8Array, ... } after the program copies
```

- A request for just the list of types is always answered. A data read with the paste event's one-time password (and a name) is answered once. Any other read that asks for data (even with the list) is answered with `clipboardRead: true` and refused with `EPERM` without it, as kitty refuses the whole request, so a test can cover both "the user allowed it" and "the user said no".
- Writes replace the whole clipboard and are answered `DONE`, or `EPERM` with `clipboard: false`. The primary selection (`loc=primary`) gets `ENOSYS`.
- `term.paste(text)` always pastes the text (bracketed when mode 2004 is on), like kitty and Ghostty do for text that doesn't come from the clipboard. `screen().pasteEvents` says whether mode 5522 is on.
- Replies of at most 4096 bytes per packet stream without holding up the terminal, in 64-byte writes like Ghostty's (see [write size](#write-size)): a 5 MB image reaches a program in under a second on a Mac, and reads, screenshots and input keep working while a program that stops reading has a reply waiting.

CLI: `testingterm clipboard --mime image/png --file shot.png`, `testingterm paste`, `testingterm clipboard --mime image/png --out copied.png`, `testingterm clipboard --list`.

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

`--enable` turns features back on after a preset, `--enable clipboard-read` answers clipboard reads, `--disable kitty-clipboard` turns off OSC 5522 (`--enable kitty-clipboard` turns it on in other presets), `--enable program-resume` turns on OSC 7577 (`testingterm resume-record` and `testingterm resume`), and `--disable program-status` leaves the OSC 7501 support query unanswered; `--term` sets `TERM`, `--xtversion <reply>` sets the XTVERSION answer (`--xtversion ""` for none), and `--write-size <bytes>` sets the write size (`--write-size 0` for whole writes). `TESTINGTERM_CAPABILITIES` sets a default preset for every terminal.
