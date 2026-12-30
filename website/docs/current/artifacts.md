---
title: Screenshots, video and profiles
description: Evidence a person can look at.
---
<!-- fixme: placeholder copy -->

## Screenshots

```js
const shot = await term.screenshot();
await term.screenshot({ name: "after-login" });
await term.screenshot({ path: "docs/menu.png", cursor: false });
```

Screenshots are pixel exact PNGs of what a person would see: fonts, colors, cursor, wide characters, emoji, box drawing and kitty graphics images. They are 2x by default (`scale`) and include a small padding around the grid (`padding`). Without a path they go to the run's artifacts folder.

## The window title

A program's window title is not part of the grid, so by default no image shows it. To show it, turn on the title bar:

```js
const term = launch("npm run dev", { titleBar: true, record: true });
```

This draws a bar with the current title above the grid, in the theme's colors, in screenshots, `pixels()`, videos and the headed window. A title too long for the bar ends in "…", and a program that set no title gets an empty bar. A video gets a new frame when only the title changes.

The bar makes the image taller and moves the grid down by `titleBarHeight` pixels (from `info()`). `box()`, `find()` and `click()` account for it, and the program still gets the same grid size and mouse positions. `frames()` still leaves out a frame where only the title changed. To check a title in a test, use `toHaveTitle`; it needs no title bar.

From the CLI, pass `--title-bar` to `testingterm run` or `testingterm new`.

## Pixels

To check what was drawn (a highlight, a color, an image) without writing a file, read the frame as raw RGBA:

```js
const frame = await term.pixels();
const [r, g, b] = frame.at(120, 48);

const box = await term.getByText("Save").box();
const button = await term.pixels({ region: box });
```

To wait for a color instead of reading it once, use `await expect(term).toHaveColorAt(point, "#rrggbb", { tolerance })`; see [waiting and assertions](waiting-and-assertions).

`pixels()` renders exactly what `screenshot()` would save. Coordinates are screenshot pixels, the same ones `click()` and `box()` use, and `at(x, y)` takes them even for a region. `rgba` holds 4 bytes per pixel, row by row from the region's top left. A `region` (`{ x, y, w, h }`, so a `Box` fits) is cropped in the engine and is much cheaper than the whole frame, so prefer one when checking pixels in a loop.

## Video

Record from launch:

```js
const term = launch("htop", { record: true });
// ...
const { video } = await term.close();
```

Or start and stop around part of a test:

```js
await term.startRecording();
await term.press("F6");
const { path, durationMs, droppedFrames } = await term.stopRecording();
```

Recordings run side by side, each with its own path and fps, so a test recorded with `--video on` can still take a 60fps clip of the moment that matters:

```js
const { path: clip } = await term.startRecording({ path: "flash.mp4", fps: 60 });
await term.press("Tab");
await term.stopRecording(clip);
```

`stopRecording()` without a path stops the latest recording `startRecording` started. It never stops the video recorded from launch (`record: true` or `--video`); that one finishes when the terminal closes. When several recordings take a frame at the same moment, the terminal renders it once for all of them.

From the CLI: `testingterm run --video on` records every terminal, `--video retain-on-failure` keeps only the failures (clips from `startRecording` are always kept). `testingterm record start [file] [--fps <n>]` and `record stop [file]` work the same way.

With `retain-on-failure`, a passing test costs about as much CPU as with `--video off`. Its frames are kept in memory, sharing what didn't change between them, and are only drawn and encoded once the test has failed. That makes closing a failed test's terminal slower: about half as long as the recording when the screen changed in every frame, longer on a busy machine, and much less when it was mostly still. A terminal that has more than 64 MB of frames, such as one that shows a new large image many times a second, starts encoding while the test runs, like `--video on`.

Videos are H.264 MP4s encoded in process (no ffmpeg needed). They can be at most 3840x2160 pixels, either way round; a larger terminal is recorded at half its size, or smaller if it has to be. Frames are only encoded when the screen changes, at up to `fps` (default 30, at most 60), and `durationMs` is the video's length. By default the mouse pointer, clicks and keys pressed are drawn into the video so viewers can follow along; turn that off with `overlay: false`. The key caption sits in the bottom-right corner on one line and never leaves the frame: when typed text is too long for the frame (or for 48 cells), the start gives way to `…` and the latest text stays visible, like a key-cast overlay. Recording stops one second after the program exits, so videos don't end with long blank tails.

Recording doesn't slow the test down. Frames are rendered and encoded on their own threads, so while a video records, input reaches the program and output reaches the screen as fast as without one. When the machine is too busy (or the frame too large) to encode every frame, the video skips frames and shows the previous one longer; `droppedFrames` from `stopRecording()` says how many. `stopRecording()` and `close()` still wait for the encoder to finish the file, which takes one or two frames' encode time. The encoder splits each frame into slices and encodes them on up to 4 cores: on an idle Apple M4, a frame where the whole screen changed takes about 17ms at 100x30 and 27ms at 120x40 at the default scale, so a busy screen of those sizes keeps up at 30fps. Larger terminals, 60fps, or a loaded machine still drop frames.

## Profiles

```js
const term = launch("node app.mjs", { profile: true });
// or
await term.startProfile();
const file = await term.stopProfile();
```

A profile is a Chrome trace you can open at [ui.perfetto.dev](https://ui.perfetto.dev). It contains:

- every action and wait, with how long waits took
- each chunk of program output, its size, and how long the terminal took to take it in
- the CPU and memory of the program's whole process tree (the process testingterm started and everything it started), read every 50ms, when the profile starts and stops, and when the program exits, so the totals cover the whole profile
- the CPU and memory of the terminal itself, read the same way
- screenshot render times, and the render time of every video frame while a recording runs

Useful for questions like "how long until the first frame?" or "does this keypress cause a burst of output?".

The `program` counter track sums the process tree, so a launcher that does its work in a child (a node script that starts Electron, a shell wrapper) shows the child's CPU. Each process also gets its own track, named like `node (pid 4242)`, for up to 32 processes, so you can see which one is busy. A track keeps the name the process had when it was first seen, so a process that execs stays on one track. A process counts from when it joined the tree. Short-lived children that finish between two samples still count in `program`: the OS adds their CPU and wakeups to the process that waited for them. The per-process tracks show only what each process used itself.

| Field | Meaning |
| --- | --- |
| `cpu_percent` | CPU time per wall time; 100 is one full core |
| `rss_mb` | Resident memory in MB |
| `interrupt_wakeups_per_s` | macOS only: times per second the processes were woken by an interrupt, like a timer firing |
| `pkg_idle_wakeups_per_s` | macOS only: wakeups per second that took the CPU package out of idle, the costly kind for battery |
| `energy_mw` | Apple silicon Macs on macOS 14 and later: energy the processes used, in milliwatts. Children that finished between samples aren't included |

Wakeups are the number to watch for idle energy use: an idle program can wake up dozens of times a second while its CPU percent stays near 0. Linux has no wakeup or energy counters, and Intel Macs never fill in the energy counter, so those fields are left out there.

The trace's `metadata.summary.program` holds the averages over the whole profile: `cpu_percent`, `rss_mb`, `max_rss_mb`, the wakeup rates and `energy_mw`, plus the number of `samples`. When the program exits, the `program` track drops to 0. The time from the exit to the end of the profile still counts as zero CPU and memory in the averages, so a program that ran for half the profile averages half its busy CPU.

`metadata.summary.terminal` holds the same averages for the terminal, plus `output_batches` (chunks of program output), `output_ms` (the time spent taking them in) and `parse_ms` (the part of it in the VT parser). `testingterm profile stop` prints both:

```
program and its child processes, on average: 2.8% cpu, 3.3 MB rss (max 3.3 MB), 20.9 interrupt wakeups/s, 1.3 package idle wakeups/s, 2.39 mW
terminal, on average: 1.2% cpu, 5.3 MB rss (max 5.6 MB), 20 interrupt wakeups/s, 0.4 package idle wakeups/s, 0.91 mW; 6.3 ms taking in 22 output batches, 0.7 ms of it parsing
```

### The terminal's side

The `terminal` counter track is the terminal itself: the `testingterm-engine` process that runs this terminal (`pid` in `info()`), without the program. Every terminal has its own engine process, so the track never mixes in another terminal's work. It has the same fields as `program`, read at the same moments, and keeps going after the program exits. It shows what consuming the program's output costs, which is useful when a change moves work between the program and the terminal: sending kitty images inline (`t=d`) or through shared memory (`t=s`), full frames or small patches.

Each chunk of program output is an `output` span on the "program output" track, lasting as long as the terminal took to take it in. Its `parse_ms` is the time spent in the VT parser, libghostty, which also decodes and stores kitty graphics images; that part is a fair proxy for what a Ghostty-family terminal pays. The rest is testingterm's own work on it: updating its copy of the screen, checking waits and answering queries.

The engine also does work a real terminal doesn't do the same way, and it shows on the `terminal` track: testingterm's screen reads, screenshots, rendering and encoding video while a recording runs, and drawing the window of a `headed` terminal. The profile's own reading every 50ms adds about 20 wakeups per second and a fraction of a percent of CPU.

A headless terminal renders nothing unless something asks for pixels: a screenshot or pixel read (`screenshot` and `pixels` spans on the "rendering" track) or a recording (a `video frame` span per rendered frame on the "video rendering" track). To see what rendering costs, start a recording during the profile:

```js
await term.startProfile();
const clip = await term.startRecording({ fps: 60 });
// drive the program
await term.stopRecording(clip.path);
const file = await term.stopProfile();
```

## Where files go

- Under `testingterm run`: the folder from `--out`, or a fresh temp folder printed at the end. Each test gets its own subfolder.
- In your own scripts: pass `artifacts: "some/folder"` to `launch`, or full paths to each call.
