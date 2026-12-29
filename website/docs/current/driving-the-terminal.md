---
title: Keys, typing and mouse
description: Send input the way a person would.
---
<!-- fixme: placeholder copy -->

## Typing

```js
await term.type("hello world");
await term.type("ls -la\n");
await term.type("slowly", { delay: 50 });
```

`\n` presses Enter. With `delay`, characters go one at a time with that many milliseconds between them; the call resolves once the last one is sent, and the next input follows it after the usual 5ms. To give the program time after the last character, wait for what it does next. Text is encoded the way the program asked for it: plain bytes normally, or key events when it turned on the kitty keyboard protocol.

## Keys

```js
await term.press("Enter");
await term.press("ctrl+c");
await term.press(["Down", "Down", "Enter"]);
await term.press("j", { count: 5 });
```

Names: `Enter`, `Tab`, `Escape`, `Backspace`, `Delete`, `Insert`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`, `F1` to `F24`, `space`, and any single character. Modifiers: `ctrl`, `shift`, `alt` (or `option`), `cmd` (or `super`), combined like `ctrl+shift+a`.

Each key is sent as its own write, a few milliseconds apart, so programs read one key at a time like they would from a person. After a lone `Escape` the gap is 60ms, so programs don't mistake Escape followed by another key for an alt sequence.

## Holding a key

`press()` sends a key's press and release together. A person holds a key for tens of milliseconds, so a program that quits on ctrl+c can be gone before the release arrives, and if it left kitty key event reporting on, the release lands in the shell as junk. `keyDown()` and `keyUp()` put a gap between the two that can wait for anything:

```js
await term.keyDown("ctrl+c");   // ctrl down, then c down
await term.waitForText("$ ");
await term.keyUp("ctrl+c");     // c up, then ctrl up
await expect(term).not.toHaveText(";1:3u");
```

The release is encoded with the modes in effect at `keyUp()`: when nothing has kitty event reporting on by then, nothing is sent. Modifiers get events of their own, which programs see in kitty's report-all mode, and every event is its own write. To release in another order, release the keys one by one: `keyUp("ctrl")`, then `keyUp("c")`.

A modifier can be held alone, `keyDown("shift")`, and applies to `press()` and mouse input until it is released, but not to `type()`. Two chords that share a modifier share the one key, which comes up with the last of them, and a modifier held alone stays down until it is released by name: `keyUp("shift")`, or `keyUp("ctrl+shift")`, which releases both. Holding or pressing a key that is already held, or releasing one that isn't, fails. Held keys don't repeat. CLI: `testingterm press ctrl+c --down`, `testingterm press ctrl+c --up`.

## Pasting

```js
await term.paste("multi\nline\ntext");
```

Uses bracketed paste when the program enabled it, so editors and shells treat it as one paste.

Without text, `paste()` presses the terminal's paste shortcut with whatever is on testingterm's clipboard. A program that turned on kitty paste events (mode 5522) gets a paste event and reads the types it wants, like an image; anything else gets the clipboard's text, or nothing when it holds none:

```js
await term.setClipboard({ "image/png": fs.readFileSync("shot.png"), "text/plain": "shot.png" });
await term.paste();
```

See [kitty clipboard](capabilities#kitty-clipboard-osc-5522).

## Input methods

`compose()` stands in for an input method (Japanese, Chinese, Korean, dead keys) while it is still composing: the text a person has typed but not yet committed. The terminal draws it underlined at the cursor, the way Ghostty does, and the program receives nothing:

```js
await term.compose("にほんご");
await term.press("Enter");     // sends nothing while composing
await expect(term).not.toHaveText("sent");
await term.screenshot();        // shows にほんご underlined at the prompt
await term.type("日本語");       // commits: ends the composition and sends the text
await term.press("Enter");
```

Like Ghostty, the composition sits at the cursor even when the cursor is hidden, so a program that leaves its hidden cursor somewhere else (after drawing an image, say) shows the composition there. Text that doesn't fit between the cursor and the right edge keeps its end and shifts left. It covers the cells under it, the cursor isn't drawn while it lasts, and kitty images placed above text cover it. A change made while the program has a synchronized update open shows when the update ends, as in Ghostty. Screenshots, `pixels()`, videos and the headed window show it, even with `overlay: false`, because it is part of what the terminal draws. `screen().composition` is `{ text, col, row, width }` (what is drawn and where), or null when nothing is composing; it is never part of `text()`, `find()` or locators, since the program didn't print it.

While composing, `press()` sends what Ghostty's key encoder sends for keys an input method holds: nothing, except plain modifier keys in kitty's report-all mode. The composition stays up. `type()` commits it: the text goes out the way Ghostty sends committed text, as plain UTF-8 with no key event, even in kitty's report-all mode (`type("")` just ends it); `compose()` again replaces it, and `compose("")` ends it without sending anything. `paste()` and mouse input go through unchanged and leave it up, as in Ghostty. A real input method usually commits on Enter; a test does that with `type()`.

## File dialogs

Like the clipboard, each terminal stands in for the system's open-file and choose-folder dialogs, so a test can answer them and a video shows them. A program that runs one of these gets the terminal's dialog instead of a window on the desktop, and waits until the test answers it:

- `osascript` with a script, from `-e`, a script file or standard input, whose result is `choose file` or `choose folder` (with `with prompt`, `of type`, `default location`, `with multiple selections allowed`, `POSIX path of (...)`, `as text`, `set` variables, and `tell` blocks and `activate` around it, whatever they target: `tell application (path to frontmost application as text)` works). With several selections allowed, a `repeat with f in picked` loop can join the paths: `set out to out & POSIX path of f & linefeed`
- `zenity --file-selection` (with `--multiple`, `--separator`, `--directory`, `--file-filter`, `--filename`, `--title`)
- `kdialog --getopenfilename` and `--getexistingdirectory` (with `--multiple`, `--separate-output`, a start folder and a filter)

A file dialog the terminal can't answer never reaches the desktop either. Save dialogs (`choose file name`, `zenity --file-selection --save`, `kdialog --getsavefilename`), an option the stand-in doesn't know, or a script around the dialog it can't follow (a `try` block, say) make the tool exit 1 with an error naming the part, such as `testingterm: unsupported choose file script: try`, and the next `fileDialog()` rejects with the same message, in order with the dialogs that did open. Every `osascript`, `zenity` or `kdialog` call without a file dialog goes to the real tool, untouched. The three are on the program's PATH even where the real tool isn't installed (so a test on a CI machine without zenity can still drive its dialogs); there a call that isn't a file dialog fails with exit status 127, like a missing command. The stand-ins are first on the program's PATH; an app that runs `/usr/bin/osascript` by its full path can run `$TESTINGTERM_FILE_PICKER/osascript` instead.

```js
await term.getByText("Add font…").click();
const dialog = await term.fileDialog();
dialog.kind;     // "open" or "folder"
dialog.types;    // what it asked for: ["public.font"], ["*.ttf", "*.otf"]
dialog.multiple; // whether it takes several paths
await dialog.choose("fixtures/Zork.ttf"); // or choose([a, b]), or cancel()
await expect(term).toHaveText("font added");
```

`choose()` takes files for an open dialog and folders for a folder dialog, relative to the current directory, more than one only when `multiple`; it doesn't enforce the type filter. The program gets exactly what the real tool prints: osascript's alias, POSIX path or text form, zenity's separated list, kdialog's lines. `cancel()` presses Cancel: osascript fails with `User canceled. (-128)`, zenity and kdialog exit 1. A dialog nobody answers stays open; the program's exit or closing the terminal cancels it, and several open at once are answered oldest first.

Videos and the [headed window](headed) draw the dialog over the terminal, a macOS-style sheet for osascript and a GTK-style dialog for zenity and kdialog, and play the answer out: the chosen file's folder, the chosen rows, the button press. Screenshots and `pixels()` never show it, and `overlay: false` turns it off. CLI: `testingterm dialog`, `testingterm dialog choose <path...>`, `testingterm dialog cancel`.

## Mouse

Mouse positions are **pixels in screenshot space**: read a point off a screenshot and click it. Or address a cell with `{ col, row }`.

```js
await term.click({ x: 412, y: 230 });
await term.click({ col: 10, row: 4 });
await term.click({ col: 10, row: 4 }, { button: "right", modifiers: ["shift"] });
await term.dblclick({ col: 3, row: 2 });
await term.move({ x: 100, y: 50 });
await term.drag({ col: 2, row: 5 }, { col: 30, row: 5 });
await term.drag({ col: 2, row: 5 }, { col: 30, row: 5 }, { steps: 30, duration: 500 });
await term.wheel(3);
```

Every mouse event reaches the program as its own write, the way a real terminal delivers them: a click's press and release go 5ms apart, and `click(point, { count: 2 })` or `dblclick` presses the second click 50ms after the first one's release, well inside any double-click interval, so a program that reacts to double clicks sees one. The gaps hold even when the engine is busy: input written late pushes the next click, wheel notch or mouse request back rather than letting it follow at once (a drag keeps its own schedule). `wheel(3)` sends three notches, 5ms apart; `scroll(lines)` moves the terminal's history at once. `click` resolves once the last release is sent.

`drag` presses, makes `steps` even moves (default 5, up to 10000) and releases. By default the moves go 5ms apart; `duration` (ms, up to 10 minutes) spreads them evenly over that time instead, like a person dragging, which matters for apps that do work on each pointer event. A `duration` shorter than `steps` × 5ms sends the moves faster than the default. Each move is placed when it is sent, so a `{ col, row }` drag still ends on its cell when `setFontSize` changes the cell size partway through.

A drag only runs while whoever asked for it is there. When the `testingterm drag` command is stopped (Ctrl-C) or the terminal is closed mid-drag, the moves not sent yet are dropped and the button is released where the pointer is, so the program is not left with it held. The same goes for any input a client queued and then left behind, such as `type --delay` or the clicks of a `count`: what was already sent stays sent (a click whose press went out gets its release), the rest is dropped, and input from other commands moves up and is sent right away.

A point past the grid (in the margin, outside the window, or a cell that no longer exists after a zoom) goes to the nearest edge cell, like a real pointer that can't leave the window, and videos and the headed window draw the pointer there too, so they show where the input actually went.

Programs only receive clicks when they turned on mouse reporting. `click` returns `{ sent }` so you can tell, and `screen().mouseTracking` says whether reporting is on. When it is off, `wheel` scrolls the terminal's own history (or sends arrow keys in full screen apps), like a real terminal.

## Clicking on text

`getByText` finds text on the screen and acts on it:

```js
await term.getByText("Save").click();
await term.getByText(/deploy \w+/).hover();
await term.getByText("Delete").nth(1).click();
```

Locators wait for the text to appear, and they're strict: if `"Save"` is on screen twice, `click()` fails and lists both places. Pick one with `.first()`, `.last()` or `.nth(i)`. Add `{ exact: true }` to match whole words only.

`term.find(text)` returns every match right now with cell and pixel positions, without waiting.

## A terminal that is behind

A real terminal can be behind: it has read a program's output but not acted on it yet, because it is busy, is decoding a large image, or sits at the end of a slow link. Some bugs only show then. `setOutputDelay(ms)` applies output that much later than it is read:

```js
await term.setOutputDelay(500);
await term.keyDown("ctrl+c");   // the program turns key events off and quits
await new Promise((resolve) => setTimeout(resolve, 200));
await term.keyUp("ctrl+c");     // the terminal hasn't seen that yet, so it still sends the release
await term.setOutputDelay(0);   // catch up
```

The program's output is still read at once, so a program that drains its output doesn't block. Everything that follows from applying it is late: the screen, the modes, and replies to queries, which also makes this a way to test query timeouts at startup with `launch(command, { outputDelay: 500 })`. Input is not delayed and is encoded with the modes applied so far. Order is kept. A new delay also applies to output still held back, so `0` catches up at once, and when the program exits or the terminal is closed everything held back is applied, so the final screen is complete. At most 64 MB is held back; past that the oldest output is applied early.

Waits see the screen as it is applied, so leave room for the delay in their timeouts; `waitForIdle` and `waitForStable` also wait for output that is held back when they start or read during their first quiet period. CLI: `testingterm output-delay 500`, `testingterm new --output-delay 500`.

## Other input

```js
await term.resize(120, 40);
await term.setFontSize(9);
await term.signal("SIGINT");
await term.focus(false);
await term.setVisible(false);
await term.scroll(-10);
```

`resize` sends the program `SIGWINCH`. `setFontSize` zooms like cmd+plus/minus: the window keeps its pixel size, the cells get smaller or bigger, and the grid is recomputed to fit, so the program gets `SIGWINCH` with new cols/rows and a new cell pixel size (`TIOCGWINSZ`, `CSI 14t`/`16t`). Pixel-drawing programs like kitty graphics apps take a different path for that than for a resize. It returns `{ cols, rows, cellWidth, cellHeight }`. `focus` reports focus changes to programs that asked for them. `setVisible` hides or shows the terminal, like switching to another tab and back: programs that turned on visibility reports (mode 2033) get `CSI ? 999 ; 2 n` when it is hidden and `CSI ? 999 ; 1 n` when it is shown again, and `CSI ? 998 n` queries answer with the current state. Nothing is sent when the state doesn't change. `launch({ visible: false })` starts hidden, so the report a program gets when it turns the mode on already says hidden. Hiding only changes the reports: rendering, screenshots, recordings and focus stay the same, so call `focus(false)` too to imitate a background tab. `scroll` moves the terminal's own view into history and only changes what screenshots show.
