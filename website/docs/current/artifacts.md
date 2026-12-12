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

Videos are H.264 MP4s encoded in process (no ffmpeg needed). Frames are only encoded when the screen changes, at up to `fps` (default 30, at most 60), and `durationMs` is the video's length. By default the mouse pointer, clicks and keys pressed are drawn into the video so viewers can follow along; turn that off with `overlay: false`. The key caption sits in the bottom-right corner on one line and never leaves the frame: when typed text is too long for the frame (or for 48 cells), the start gives way to `…` and the latest text stays visible, like a key-cast overlay. Recording stops one second after the program exits, so videos don't end with long blank tails.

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
- each chunk of program output and its size
- the CPU and memory of the program's whole process tree (the process testingterm started and everything it started), read every 50ms, when the profile starts and stops, and when the program exits, so the totals cover the whole profile
- screenshot and video frame render times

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

The trace's `metadata.summary.program` holds the averages over the whole profile: `cpu_percent`, `rss_mb`, `max_rss_mb`, the wakeup rates and `energy_mw`, plus the number of `samples`. When the program exits, the `program` track drops to 0 and sampling stops. The time from the exit to the end of the profile still counts as zero CPU and memory in the averages, so a program that ran for half the profile averages half its busy CPU. `testingterm profile stop` prints them.

## Where files go

- Under `testingterm run`: the folder from `--out`, or a fresh temp folder printed at the end. Each test gets its own subfolder.
- In your own scripts: pass `artifacts: "some/folder"` to `launch`, or full paths to each call.
