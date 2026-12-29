---
title: Waiting and assertions
description: Wait for what you expect instead of sleeping, and keep tests from flaking.
---
<!-- fixme: placeholder copy -->

Terminal programs render asynchronously: output arrives in chunks, screens redraw, spinners spin. A test that reads the screen at the wrong moment fails randomly. testingterm avoids this the way good browser testing tools do: **every check waits**.

## Assertions wait

```js
await expect(term).toHaveText("Ready");
await expect(term).toHaveText(/\d+ passed/);
await expect(term).not.toHaveText("Loading");
await expect(term).toHaveTitle("vim");
await expect(term).toHaveClipboard("copied text");
await expect(term).toHaveResumeRecord({ argv: ["/usr/bin/my-tui", "--session", "1"] });
await expect(term).toHaveStatus({ state: "blocked", kind: "permission" });
await expect(term).toHaveColorAt({ x: 60, y: 60 }, "#1ec81e");
await expect(term).toHaveCursorAt({ col: 2, row: 0 });
await expect(term).toHaveExited({ code: 0 });
await expect(term).toHaveScreen("exact\nscreen contents");
await expect(term.getByText("Error")).not.toBeVisible();
await expect(term.getByText("item")).toHaveCount(3);
```

Each one waits until it passes or the timeout runs out (5 seconds by default; pass `{ timeout }` to change one). Failures include the screen at the moment they gave up.

They don't poll. An assertion checks again each time something it reads changes: a new frame is presented, or the title, clipboard, resume record or exit changes, or the program sends a status report. It passes on the first state that satisfies it, within a millisecond or so, and a screen that is up for only a few milliseconds is still seen. `.not` passes on the first state where the condition doesn't hold, so `expect(term).not.toHaveText("Loading")` waits for `Loading` to go away. Once the program has exited, the screen can't change any more, so an assertion that hasn't passed fails right away instead of waiting out its timeout (`toHaveResumeRecord` still waits, since a record can go away after its owner exits).

`toHaveColorAt(point, "#rrggbb", { tolerance })` checks what was drawn, for programs that draw with kitty graphics or colored cells. `point` is screenshot pixels (the same as `click()`) or a `{ col, row }` cell, which means the cell's center. `tolerance` is the largest difference allowed per channel (default 0); scaled images and video frames blend at their edges, so 16 is a good start there. `.not` waits for a color to go away, like a hover highlight.

`toHaveClipboard` checks what the program copied with OSC 52. A string must match exactly, because a copy that is off by a newline is a bug. Pass a regex for a looser check.

`toHaveResumeRecord({ argv, cwd })` waits until the program has an OSC 7577 resume record, with that `argv` and `cwd` when you pass them (needs the [`programResume` capability](capabilities#program-resume-osc-7577)). `.not.toHaveResumeRecord()` waits until it has none; `.not.toHaveResumeRecord({ argv })` waits until the record is not that one (or there is none). A failure shows the current record and what happened to the last report.

`toHaveStatus({ id, state, kind, progress, app, title, msg })` waits until the program has an OSC 7501 status record ([Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status), what pixel's `setStatus` sends) with every field you pass, compared exactly; `title` and `msg` are the decoded text. Leave `id` out to check the root record, the one sent without an id; pass `id: "agents/a1"` for another. `.not.toHaveStatus({ state: "working" })` waits until the record is not working (or is gone). A failure shows every record and what happened to the last report, such as `ignored: unknown state: busy`. `term.statusReports()` has the whole history, to check that a program went through `blocked` before `done`. The program's exit drops `working` and `blocked` records, as the protocol says, so check those before it exits.

Regexes work as in JavaScript, lookaheads, lookbehinds, backreferences and flags included: `/^ok$/m` matches a whole line, `/ok/i` ignores case.

`expect(value)` with anything other than a terminal or locator checks once: `toBe`, `toEqual`, `toBeTruthy`, `toContain`, `toMatch`, `toBeGreaterThan`, `toBeLessThan`, and `.not`.

## Explicit waits

```js
await term.waitForText("Listening on");
const match = await term.waitForText(/port (\d+)/);
await term.waitForGone("Loading...");
await term.waitForStable(200);
await term.waitForIdle(100);
await term.waitForTitle("done");
const { exitCode, signal } = await term.waitForExit();
```

- **`waitForStable(ms)`**: the screen did not change for `ms`: no change to text, colors, the cursor or kitty graphics images. Redrawing an identical image does not count as a change. Use it after animations and spinners, before taking screenshots.
- **`waitForIdle(ms)`**: the program printed nothing for `ms`.
- Add `{ scrollback: true }` to text waits to search lines that scrolled off the top.

Waits run inside the engine and resolve the moment the condition holds. If the program exits while you wait for text that never came, or for text to go away, the wait fails right away instead of timing out.

Waits, like every read, screenshot and video frame, see the screen the terminal presented, not one it is halfway through drawing. A program that draws inside a synchronized update (mode 2026) is shown when the update ends: until then waits and reads see the frame from before it, so `waitForText("Done")` doesn't resolve while the rest of the screen is still missing, and a screenshot taken right after shows the whole frame. Like Ghostty, an update the program leaves open is shown after 1 second (or as soon as its output ends), and waits resolve then. `waitForStable` doesn't resolve while an update is open, since a new frame is on its way. The title, modes, clipboard and `scrollback()` are not held back; `{ scrollback: true }` waits check once the update is shown.

## Every frame

Checks and waits look at the screen when they run, so a glitch that is on screen for a single frame is usually gone by then. `term.frames(action)` captures every frame the terminal presented while `action` ran: the screen when each synchronized update (mode 2026) ends, and after each batch of output outside one. It doesn't depend on timing, so "this never shows" becomes a test that fails every time it should.

The action does its own waiting; capture stops when it settles:

```js
const { frames } = await term.frames(async () => {
  for (const key of "abcdefghij") {
    await term.type(key);
    await term.waitForText(`row: ok ${key}`);
  }
});
expect(frames.filter((frame) => frame.text.includes("WRAPPED"))).toEqual([]);
```

Each frame has `at` (milliseconds since the call), `text` and `screen`. For programs drawn with kitty graphics, pass `{ pixels: { region } }` and read `await frame.pixels()`. A synchronized update a program leaves open ends after 1 second, like in Ghostty. CLI: `testingterm frames start`, then `testingterm frames stop`.

## Avoiding flaky tests

- **Never sleep.** A fixed delay is either too short on a slow machine or wasted time on a fast one. Wait for the text, title or exit you actually expect.
- **Wait before acting.** `getByText(...).click()` already waits; with raw coordinates, wait for something on screen first.
- **Wait for stability before screenshots** of screens with animations: `await term.waitForStable(150)`.
- **Make the environment fixed.** Set `cols` and `rows`, use `isolate: true` so user config doesn't leak in, and pass the `env` your program reads.
- **Assert on what users see**, not on internals: the text, the colors (`term.styles()`), the exit code.
- **Prefer strict locators.** If text appears twice, choose with `.nth()` instead of hoping the first match is the right one.
