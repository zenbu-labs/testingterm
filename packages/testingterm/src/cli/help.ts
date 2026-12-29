interface CommandHelp {
  summary: string;
  usage: string;
  body: string;
}

// fixme: placeholder copy
const COMMANDS: Record<string, CommandHelp> = {
  run: {
    summary: "Run test scripts and print the results",
    usage: "testingterm run <file|dir|glob...> [options] [-- <args...>]\n       testingterm run -e '<code>' [-- <args...>]",
    body: `
Runs JavaScript or TypeScript files that use the testingterm library, then
prints what passed, what failed, and where the screenshots, videos and
profiles are. A file can be a plain script (top level await) or declare
tests with test() while it loads: at its top level, or in a helper it calls
there. A test declared later (in a callback, or inside another test) never
runs, so its file fails. "testingterm" resolves to this CLI's copy, nothing
to install.

Pass files, directories (every *.test.* and *.spec.* file inside, skipping
node_modules), or quoted globs like "tests/**/*.test.mjs", which testingterm
expands itself so they work the same in every shell and in npm scripts.

Arguments after -- go to every file: inside a file, process.argv is
[node, <the file's absolute path>, ...args], as with node <file> <args>, so
process.argv.slice(2) and util.parseArgs() read them. With -e the file is a
temporary one holding the code.

Options:
  -e, --eval <code>     Run code directly; launch, expect and test are in scope
  --headed              Show every terminal in a window while it runs
  --slow-mo <ms>        Pause after every action (pairs well with --headed)
  --video <mode>        on, off or retain-on-failure (default off)
  --title-bar           Show the window title above the grid in screenshots,
                        videos and windows
  --profile             Record a performance profile for every terminal
  --out <dir>           Where artifacts go (default a fresh temp folder)
  --timeout <ms>        Default timeout for waits and assertions (default 5000)
  --test-timeout <ms>   Timeout for each test (default 30000)
  --retries <n>         Retry failed tests n times
  --workers <n>         Files to run at once (default: number of CPUs)
  --grep <pattern>      Only run tests whose name matches
  --theme <name>        Theme for every terminal (testingterm themes lists them)
  --capabilities <preset>
                        Imitate another terminal for every terminal: full,
                        xterm, apple-terminal, tmux, basic, dumb
  --json                Print results as JSON

Examples:
  testingterm run tests/menu.test.mjs
  testingterm run tests
  testingterm run "tests/**/*.test.ts"
  testingterm run -e 'const t = launch("ls"); await expect(t).toHaveText("package.json"); await t.screenshot()'
  testingterm run tests/*.mjs --video retain-on-failure --headed
  testingterm run record.mjs --video on -- demo.mp4 --fast
`,
  },
  new: {
    summary: "Start a program in a new terminal and print its id",
    usage: "testingterm new [options] [-- <command...>]",
    body: `
Starts a terminal that stays open between commands, so you can drive it step
by step: screen, press, type, click, screenshot. Without a command it runs
your shell. Close it with testingterm close.

Options:
  --name <name>         A name to find it by (also used in file names)
  --size <cols>x<rows>  Grid size (default 100x30)
  --cwd <dir>           Working directory (default the current one)
  --env KEY=VALUE       Extra environment variable (repeatable)
  --theme <name>        dark, light, ghostty, rex, or any theme from testingterm themes
  --headed              Show the terminal in a window
  --title-bar           Show the window title above the grid in screenshots,
                        videos and the window
  --record [file]       Record a video from the start
  --profile [file]      Record a profile from the start
  --isolate             Give the program a fresh, empty HOME
  --hidden              Start hidden, like a background tab that was never
                        shown (see testingterm visibility)
  --output-delay <ms>   Apply the program's output this much later than it is
                        read (see testingterm output-delay)
  --capabilities <preset>
                        Imitate another terminal: full, xterm, apple-terminal,
                        tmux, basic, dumb (default full)
  --disable <features>  Turn features off, comma separated: mouse,
                        bracketed-paste, focus-events, synchronized-output,
                        alternate-screen, kitty-keyboard, kitty-graphics,
                        clipboard, kitty-clipboard, program-status,
                        hyperlinks, title, graphemes
  --enable <features>   Turn features back on after a preset, or turn on
                        clipboard-read (answer OSC 52 read queries) or
                        program-resume (act as an OSC 7577 terminal: give
                        the program a token and keep its resume record)
  --colors <n>          truecolor, 256, 16, 8 or none
  --term <name>         The TERM the program sees
  --xtversion <reply>   The terminal's answer to XTVERSION (CSI > q), like
                        "kitty(0.42.1)"; "" for no answer (default: what the
                        preset's terminal answers, ghostty <version> for full)
  --write-size <bytes>  The most bytes written to the program in one write(),
                        so big pastes arrive in as many reads as in the real
                        terminal; 0 writes everything at once (default: 64
                        like Ghostty in full, 128 xterm, 16384 tmux, else 0)
  --json                Print the terminal's details as JSON

Examples:
  testingterm new -- htop
  testingterm new --name app --size 120x40 -- npm run dev
  testingterm new --headed --record -- python3 tui.py
  testingterm new --capabilities apple-terminal -- ./my-tui
  testingterm new --disable mouse,kitty-keyboard --colors 16 -- ./my-tui
  testingterm new --xtversion "kitty(0.42.1)" -- ./my-tui
  testingterm new --write-size 0 -- ./my-tui
`,
  },
  ls: {
    summary: "List running terminals",
    usage: "testingterm ls [--json]",
    body: `
Lists terminals started with testingterm new and terminals that running
scripts opened, with the ids the other commands take, the engine's pid and
the pid the program started with. testingterm processes shows which of the
program's processes are still running.
`,
  },
  screen: {
    summary: "Print the screen's text, cursor and modes",
    usage: "testingterm screen [--id <id>] [options]",
    body: `
Prints the visible screen as text. The header line has the cursor position,
title and modes (alternate screen, mouse tracking) that decide how the
program reacts to input. While the program has a synchronized update (mode
2026) open, the screen is the frame from before it, as a real terminal shows.

Options:
  --styles              Include colors and bold/underline for each span
  --json                Everything as JSON
`,
  },
  scrollback: {
    summary: "Print everything the program printed, including scrolled-off lines",
    usage: "testingterm scrollback [--id <id>]",
    body: "",
  },
  clipboard: {
    summary: "Print or set the terminal's clipboard: text, or any MIME type",
    usage: "testingterm clipboard [--id <id>] [text] [--json]\n       testingterm clipboard [--id <id>] --mime <type> --file <path> [--mime <type> --file <path>...]\n       testingterm clipboard [--id <id>] --mime <type> --out <path>\n       testingterm clipboard [--id <id>] --list [--json]",
    body: `
Without arguments, prints the clipboard's text: the last OSC 52 or OSC 5522
copy, with control characters shown as \\xNN (--json prints the exact value).
Exits 1 when nothing was copied. With text, puts it on the clipboard for
programs that read it with an OSC 52 query (start them with
--enable clipboard-read) or OSC 5522. The system clipboard is never touched.

  --mime <type> --file <path>
                        Replace the clipboard with these files, one per MIME
                        type (repeat the pair), like an image next to text
  --mime <type> --out <path>
                        Save what the clipboard holds for one MIME type, like
                        an image the program copied with OSC 5522
  --list                Print each MIME type on the clipboard and its size

Examples:
  testingterm clipboard --mime image/png --file shot.png --mime text/plain --file name.txt
  testingterm paste
  testingterm clipboard --mime image/png --out copied.png
`,
  },
  "resume-record": {
    summary: "Print the program's OSC 7577 resume record, or every report",
    usage: "testingterm resume-record [--id <id>] [--json] [--reports]",
    body: `
Prints the command the program reported to bring itself back (start the
terminal with --enable program-resume), with its working directory, owning
pid and time. Arguments are shown quoted with control characters as \\xNN;
--json prints the exact record, or null. Exits 1 when there is no record and
says what happened to the last report.

--reports prints every report the program sent instead, oldest first, with
what the terminal did with it: accepted, cleared, rejected (and the owner's
record removed) or ignored, and why. With --json it is an array.
`,
  },
  resume: {
    summary: "Quit a terminal and start the program's resume command",
    usage: "testingterm resume [--id <id>] [--json]",
    body: `
Closes the terminal the way a terminal quits (the program gets SIGHUP and its
OSC 7577 record is kept), then starts the recorded command in a new terminal
with the same settings, in the record's working directory, and prints the new
id like testingterm new. An --isolate terminal keeps its HOME, so the program
finds the state it saved. Fails, leaving the terminal open, when there is no
record or the working directory it would use no longer exists.

The record is what the terminal holds when it closes: reports the program
sends after the hangup (in its SIGHUP handler) are not seen, like in a real
terminal that has quit. Programs should report when their command changes,
not on exit.

Example:
  testingterm new --enable program-resume --isolate -- ./my-tui
  testingterm resume-record
  testingterm resume
  testingterm screen
`,
  },
  status: {
    summary: "Print what the program reports it is doing (OSC 7501), or every report",
    usage: "testingterm status [--id <terminal>] [--json] [--reports]",
    body: `
Prints the program's OSC 7501 status records (the Program Status Protocol,
pixel's setStatus), one per line, the root record first: id, state, then
the kind, progress, app, title and msg it reported, title and msg decoded
and quoted. A record without an app shows its parent's. state=clear removes
a record and every record beneath it; the program's exit and a new shell
prompt (OSC 133 A) drop working and blocked records, a full reset drops
all. --json prints the records as an array of { id, state, kind, progress,
app, title, msg }, with null for anything not reported. Exits 1 when there
are no records and says what happened to the last report.

--reports prints every report the program sent instead, oldest first, with
the time it arrived (UTC) and what the terminal did with it: accepted,
cleared or ignored, and why. With --json it is an array.

Example:
  testingterm new -- ./my-agent
  testingterm status
  testingterm status --reports
`,
  },
  dialog: {
    summary: "Answer the file dialog the program opened: show it, choose paths or cancel",
    usage: "testingterm dialog [--id <terminal>] [--json] [--timeout <ms>]\n       testingterm dialog [--id <terminal>] choose <path...>\n       testingterm dialog [--id <terminal>] cancel",
    body: `
The terminal stands in for the system's open-file and choose-folder dialogs,
the way it has its own clipboard: a program that runs osascript with a
choose file or choose folder script, zenity --file-selection, or kdialog
--getopenfilename or --getexistingdirectory gets this terminal's dialog
instead of a window on the desktop, and waits until it is answered. A file
dialog it can't answer never reaches the desktop either: a save dialog
(choose file name, zenity --save, kdialog --getsavefilename), an option or
a script construct the stand-in doesn't know exits 1 with "testingterm:
unsupported ..." naming the part. Every osascript, zenity or kdialog call
without a file dialog goes to the real tool. The program finds them on its
PATH; one that runs /usr/bin/osascript by its full path can use
$TESTINGTERM_FILE_PICKER/osascript instead.

Without arguments, waits for a dialog (up to --timeout, default 5000ms) and
prints the oldest open one: its id, kind (open or folder), the tool, the
file types it asked for, whether it takes several paths, its prompt and the
folder it opened in. --json prints them as { id, kind, tool, types,
multiple, prompt, folder }. A refused dialog takes its place in that order
and fails the command with its "unsupported ..." error.

choose answers it with these paths (relative ones from the current
directory): files for an open dialog, folders for a folder dialog, more
than one only when it takes several. The type filter is not enforced.
cancel presses Cancel, and the program sees what the real tool does on
cancel. Videos and the headed window draw the dialog, the chosen rows and
the button press; screenshots never do. A dialog nobody answers stays open
until the program exits or the terminal closes, which cancel it.

Examples:
  testingterm click 120 40
  testingterm dialog
  testingterm dialog choose fixtures/Zork.ttf
  testingterm dialog cancel
`,
  },
  find: {
    summary: "Show where text is on screen, in cells and screenshot pixels",
    usage: "testingterm find [--id <id>] <text> [--regex]",
    body: `
Prints each match with its row, column and the pixel center you can pass to
testingterm click. --regex takes a JavaScript regex; start it with (?i) to
ignore case.
`,
  },
  type: {
    summary: "Type text like a person at a keyboard",
    usage: "testingterm type [--id <id>] <text> [--delay <ms>]",
    body: `
Types the text. \\n presses Enter. --delay types one character at a time, waiting
<ms> between characters. The next command's input follows the last character
after the usual 5ms gap, not after another delay.

Examples:
  testingterm type "hello world"
  testingterm type 'ls -la\\n'
`,
  },
  press: {
    summary: "Press keys",
    usage: "testingterm press [--id <id>] <key...> [--count <n>]\n       testingterm press [--id <id>] <key> --down | --up",
    body: `
Presses each key in order. Keys: Enter, Tab, Escape, Backspace, Up, Down,
Left, Right, Home, End, PageUp, PageDown, F1-F12, space, or a character,
with modifiers like ctrl+c, shift+Tab, alt+x, cmd+s.

--down presses one key and keeps it held, --up releases it, so the program can
change state in between. A modifier alone works too (shift --down), and applies
to press and the mouse until it is released. Only a program that turned on
kitty key event reporting receives releases, and the release is encoded with
the modes in effect when it is sent. Held keys don't repeat.

Examples:
  testingterm press Enter
  testingterm press Down Down Enter
  testingterm press ctrl+c
  testingterm press j --count 5
  testingterm press ctrl+c --down
  testingterm press ctrl+c --up
`,
  },
  paste: {
    summary: "Paste text, or press the paste shortcut to paste the clipboard",
    usage: "testingterm paste [--id <id>] [text]",
    body: `
With text, pastes it (bracketed paste when the program turned it on). Without
text, does what the terminal's paste shortcut does with the clipboard: a
program that turned on kitty paste events (mode 5522) gets a paste event
listing the clipboard's MIME types and reads what it wants with OSC 5522;
anything else gets the clipboard's text, or nothing when it has none.
`,
  },
  compose: {
    summary: "Show uncommitted input method text at the cursor, or end it",
    usage: "testingterm compose [--id <id>] <text>\n       testingterm compose [--id <id>] --end",
    body: `
Stands in for an input method (Japanese, Chinese, Korean, dead keys) in the
middle of composing: the terminal draws the text underlined at the cursor,
like Ghostty, and the program receives nothing. Running it again replaces the
text; --end ends the composition without sending anything. testingterm screen
shows it, but it is never part of the screen's text.

While it lasts, press sends what Ghostty sends for keys the input method
holds: nothing, except plain modifiers in kitty's report-all mode. type
commits: it ends the composition and sends its text. A real input method
usually commits on Enter, which you do with type.

Examples:
  testingterm compose にほんご
  testingterm press Enter
  testingterm type 日本語
  testingterm compose --end
`,
  },
  click: {
    summary: "Click at a pixel, a cell, or on text",
    usage: "testingterm click [--id <id>] <x> <y> [options]\n       testingterm click [--id <id>] --text <text> [options]",
    body: `
Coordinates are pixels in screenshot space, so a point read off a screenshot
clicks that spot. --cell takes a column and row instead. --text waits for the
text and clicks its center. Programs only see clicks when they turned on mouse
reporting; the output says whether the click was sent. Like a real terminal,
the press and the release reach the program as separate writes, 5ms apart.

Options:
  --cell                x and y are column and row
  --text <text>         Click this text (waits for it)
  --nth <n>             Which match when the text appears more than once
  --right / --middle    Another button
  --double              Double click: the second click is pressed 50ms after
                        the first is released
  --timeout <ms>        How long --text waits (default 5000)

Examples:
  testingterm click 412 230
  testingterm click --cell 10 4
  testingterm click --text "Save"
`,
  },
  move: {
    summary: "Move the mouse (hover)",
    usage: "testingterm move [--id <id>] <x> <y> [--cell]",
    body: "",
  },
  drag: {
    summary: "Drag with the left button from one point to another",
    usage: "testingterm drag [--id <id>] <x1> <y1> <x2> <y2> [--cell] [--steps <n>] [--duration <ms>]",
    body: `
Presses at the first point, moves to the second in --steps even moves
(default 5, up to 10000), and releases. The moves go 5ms apart unless
--duration (up to 600000) spreads them evenly over that many milliseconds,
like a person dragging. A duration shorter than steps x 5ms sends them
faster than the default.

Stopping the command (Ctrl-C) stops the drag: the moves not sent yet are
dropped, the button is released where the pointer is, and later input is
sent right away.

Examples:
  testingterm drag --cell 2 2 30 4
  testingterm drag --cell 2 2 30 4 --steps 30 --duration 500
`,
  },
  wheel: {
    summary: "Scroll the mouse wheel (positive is down)",
    usage: "testingterm wheel [--id <id>] <lines> [<x> <y>]",
    body: "",
  },
  wait: {
    summary: "Wait for text, quiet, a steady screen, or exit",
    usage: "testingterm wait [--id <id>] <condition> [--timeout <ms>]",
    body: `
Waits until the condition holds and exits 0, or prints the screen and exits
1 after the timeout (default 5000ms). Prefer this to sleeping. Screen
conditions see what a real terminal shows: a synchronized update counts once
it ends, or after 1 second if the program leaves it open.

Conditions:
  --text <text>         The text is on screen
  --regex <pattern>     A JavaScript regex matches the screen; (?i) at its
                        start sets a flag (i, m, s, u or v)
  --gone <text>         The text is no longer on screen
  --idle <ms>           The program printed nothing for this long
  --stable <ms>         The screen, including images, did not change for this long
  --title <text>        The title contains the text
  --exit                The program exited (prints the exit code)
  --scrollback          Search the whole history, not just the screen

Examples:
  testingterm wait --text "Ready"
  testingterm wait --stable 300
  testingterm wait --exit --timeout 60000
`,
  },
  screenshot: {
    summary: "Save a PNG of the terminal",
    usage: "testingterm screenshot [--id <id>] [file]",
    body: `
Saves a pixel-exact PNG and prints its path. Without a file it goes in the
terminal's artifacts folder.

Options:
  --no-cursor           Leave the cursor out
`,
  },
  record: {
    summary: "Record a video",
    usage: "testingterm record [--id <id>] start [file] [--fps <n>]\n       testingterm record [--id <id>] stop [file]",
    body: `
Records an MP4 of the terminal, with the mouse pointer, clicks and key
presses drawn in. Several recordings can run at once, each with its own file
and fps (up to 60, default 30), next to the video from new --record. stop
finishes the given file, or the latest one started with record start, and
prints its path. The video from new --record finishes when the terminal
closes.

Recording never slows down input or output: when the machine is too busy to
encode every frame, frames are dropped and the video shows the previous one
longer. stop prints how many.

Examples:
  testingterm record start
  testingterm record start /tmp/glitch.mp4 --fps 60
  testingterm record stop /tmp/glitch.mp4
`,
  },
  frames: {
    summary: "Capture every frame the terminal presents",
    usage: "testingterm frames [--id <id>] start [--max <n>]\n       testingterm frames [--id <id>] stop [--json]",
    body: `
Captures the screen each time the terminal presents a frame: when a
synchronized update (mode 2026) ends, and after each batch of output outside
one. Frames identical to the one before are skipped. Use it to catch a
glitch that is on screen for a single frame. stop prints each frame as a
"--- frame N +<ms>ms" header and its text; --json prints every frame's full
screen.

Options:
  --max <n>             Stop with an error after n frames (default 10000)
  --json                Print the frames as JSON

Examples:
  testingterm frames start
  testingterm type "a"
  testingterm wait --text "row: ok a"
  testingterm frames stop
`,
  },
  profile: {
    summary: "Record a performance profile",
    usage: "testingterm profile [--id <id>] start [file]\n       testingterm profile [--id <id>] stop",
    body: `
Records what the program printed and when, the CPU and memory of the
program and every process it started, the CPU and memory of the terminal
itself (its engine process) and how long it took on each chunk of output,
and every action and wait. On macOS it also records interrupt and package
idle wakeups per second, and on Apple silicon with macOS 14 or later,
energy in milliwatts. A headless terminal renders nothing unless a
screenshot or recording asks for it; record during the profile to see
render times. stop prints the path of a trace you can open at
https://ui.perfetto.dev and the program's and the terminal's averages over
the profile. The terminal's numbers include the profile's own reading every
50ms, about 20 wakeups a second.
`,
  },
  theme: {
    summary: "Switch a running terminal to another theme",
    usage: "testingterm theme [--id <id>] <name>\n       testingterm theme [--id <id>] [--base <name>] [--background <#hex>] [--foreground <#hex>] [--cursor <#hex>] [--cursor-text <#hex>]",
    body: `
Applies a theme right away: dark, light, or any Ghostty or Rex theme by name
(case and spaces don't matter). "ghostty" and "rex" use the theme your
Ghostty config or Rex settings pick (add :light or :dark to choose a side).
Pass colors to override parts of a theme. Programs that asked for color
scheme reports (mode 2031) are told when the switch flips dark and light.

Examples:
  testingterm theme Dracula
  testingterm theme "Catppuccin Mocha"
  testingterm theme ghostty
  testingterm theme rex:light
  testingterm theme --base Nord --background "#000000"
`,
  },
  themes: {
    summary: "List the themes testingterm knows",
    usage: "testingterm themes [filter] [--json]",
    body: `
Lists dark, light, ghostty, rex and every bundled Ghostty and Rex theme. A
filter keeps names that contain it.

Examples:
  testingterm themes
  testingterm themes catppuccin
`,
  },
  resize: {
    summary: "Change the grid size",
    usage: "testingterm resize [--id <id>] <cols> <rows>",
    body: "",
  },
  "font-size": {
    summary: "Change the font size like cmd+plus/minus",
    usage: "testingterm font-size [--id <id>] <points> [--json]",
    body: `
Zooms like a real terminal: the window keeps its pixel size, the cells get
bigger or smaller (4 to 96 points; the launch font size is 13 unless set)
and the grid is recomputed. The program gets SIGWINCH with the new cols/rows
and cell pixel size. Prints the new grid and cell size.

Options:
  --json                Print { cols, rows, cellWidth, cellHeight }

Examples:
  testingterm font-size 9
  testingterm font-size 20 --json
`,
  },
  visibility: {
    summary: "Show or hide the terminal for programs that watch visibility",
    usage: "testingterm visibility [--id <id>] <visible|hidden>",
    body: `
Sets whether the terminal is visible, like switching to another tab and
back. Programs that asked for visibility reports (mode 2033) get
CSI ? 999 ; 2 n when it becomes hidden and CSI ? 999 ; 1 n when it is shown
again, and CSI ? 998 n queries answer with it. Nothing is sent when the
state doesn't change. Only the reports change: rendering, screenshots,
recordings and focus stay the same. Start a terminal hidden with
testingterm new --hidden.

Examples:
  testingterm visibility hidden
  testingterm visibility visible
`,
  },
  "output-delay": {
    summary: "Put the terminal behind: apply the program's output later",
    usage: "testingterm output-delay [--id <id>] <ms>",
    body: `
Imitates a terminal that is behind, because it is busy or at the end of a slow
link. The program's output is still read at once, so the program never blocks,
but applied that many milliseconds later, in order: the screen, the modes and
the replies to queries are all late. Input is not delayed, and is encoded with
the modes applied so far. 0 catches up at once. When the program exits,
everything held back is applied. Start a terminal behind with
testingterm new --output-delay <ms>.

Examples:
  testingterm output-delay 200
  testingterm output-delay 0
`,
  },
  signal: {
    summary: "Send a signal to the program",
    usage: "testingterm signal [--id <id>] <signal>",
    body: `
Examples:
  testingterm signal SIGINT
  testingterm signal TERM
`,
  },
  info: {
    summary: "Print the terminal's process ids, sizes and recording state as JSON",
    usage: "testingterm info [--id <id>]",
    body: `
pid is the engine's process id and programPid the program's (null once the
program has exited). testingterm processes lists the program's children too.
`,
  },
  processes: {
    summary: "List the program's live processes: pid, parent pid and name",
    usage: "testingterm processes [--id <id>] [--json]",
    body: `
Prints the program and all its live descendants, the program first, one
"pid ppid name" row each, so you can attach a profiler (sample, perf) to the
right process without finding it by name with ps or pgrep. Prints nothing but
a note once the program has exited (an empty array with --json).

Options:
  --json                Print [{ pid, ppid, name }] as JSON
`,
  },
  close: {
    summary: "Close a terminal",
    usage: "testingterm close [--id <id>] [--all]",
    body: `
Stops the program and the terminal, finishing any video or profile, and
prints their paths.
`,
  },
  verify: {
    summary: "Experimental: have Claude Code or Codex check the terminal",
    usage: "testingterm verify [--id <id>] <what should be true> [options]",
    body: `
Starts a coding agent over ACP (Claude Code if installed, otherwise Codex,
with their own sign-in) to look at the terminal and decide whether the
statement is true. Exits 0 on pass and 1 on fail, printing the agent's reason
and, on failure, a screenshot and notes.

Options:
  --agent <name>        claude or codex
  --model <model>       Model for the agent
  --effort <level>      Reasoning effort, if the agent supports it
  --interact            Let the agent press keys and click
  --timeout <ms>        Default 180000
  --json                Print the result as JSON
`,
  },
  report: {
    summary: "Record a check result (used by agents during verify)",
    usage: "testingterm report [--id <id>] --pass <reason>\n       testingterm report [--id <id>] --fail <reason>",
    body: "",
  },
  setup: {
    summary: "Install the testingterm skill for coding agents",
    usage: "testingterm setup [--yes]",
    body: `
Installs the testingterm skill for Claude Code, Codex, Cursor and Gemini so
they know how to test terminal apps with testingterm.
`,
  },
  upgrade: {
    summary: "Upgrade to the latest release",
    usage: "testingterm upgrade [--check]",
    body: `
Downloads and installs the latest release of this install's channel. Does
nothing when already up to date. --check only reports whether there is one.
`,
  },
  version: {
    summary: "Print the version",
    usage: "testingterm version",
    body: "",
  },
};

function block(text: string): string {
  return `${text.trim()}\n`;
}

export function rootHelp(): string {
  const width = Math.max(...Object.keys(COMMANDS).map((name) => name.length));
  const lines = Object.entries(COMMANDS).map(([name, help]) => `  ${name.padEnd(width)}  ${help.summary}`);
  // fixme: placeholder copy
  return block(`
Usage: testingterm <command> [args]

Test terminal apps: run them in a real terminal, drive them with keys and
mouse, read the screen, and capture screenshots, videos and profiles.

Commands:
${lines.join("\n")}

Commands that act on a terminal take --id <id> (see testingterm ls); with one
terminal running they use it.

Run testingterm <command> --help for details.
`);
}

export function commandHelp(name: string): string | null {
  const help = COMMANDS[name];
  if (!help) return null;
  return block(`${help.summary}\n\nUsage: ${help.usage}\n${help.body ? `\n${help.body.trim()}\n` : ""}`);
}
