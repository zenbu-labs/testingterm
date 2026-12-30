---
title: CLI
description: Every testingterm command.
---
<!-- fixme: placeholder copy -->

`testingterm --help` lists the commands and `testingterm <command> --help` explains one. Commands that act on a terminal take `--id <id>` when more than one is running.

Every command can be piped into a reader that stops early, like `head` or `grep -m 1`. When the reader goes away, testingterm stops quietly with exit status 141 (128 + SIGPIPE, like other Unix tools). `run` closes the terminals its tests started (no new ones start) and waits for them to write their videos and profiles before it exits.

## Running scripts

| Command | Description |
| --- | --- |
| `run <files, dirs or globs...>` | Run scripts and test files and print results. Quoted globs and directories are expanded by testingterm. Arguments after `--` go to every file, which sees `process.argv` as `[node, <file>, ...args]`. See [writing tests](writing-tests#running-files) |
| `run -e '<code>'` | Run code directly with `launch`, `expect` and `test` in scope |

## Terminals

| Command | Description |
| --- | --- |
| `new [options] [-- command]` | Start a terminal and print its id. Options include `--title-bar` (show the [window title](artifacts#the-window-title) in screenshots and videos), `--hidden` (start hidden, see `visibility`), `--output-delay <ms>` (start behind, see `output-delay`), `--capabilities`, `--term`, `--xtversion <reply>` (its answer to XTVERSION, `""` for none) and `--write-size <bytes>` (bytes per write to the program, `0` for whole writes); see [capabilities](capabilities) |
| `ls` | List running terminals with the engine's pid and the pid the program started with |
| `close [--all]` | Close a terminal, finishing any video or profile |
| `resume` | Close a terminal like a terminal quits and start the program's OSC 7577 resume command in a new one (`new --enable program-resume`) |

## Reading

| Command | Description |
| --- | --- |
| `screen [--styles] [--json]` | Screen text with cursor, title and modes |
| `scrollback` | Everything printed |
| `clipboard [text]` | Print the clipboard's text, what the program copied with OSC 52 or OSC 5522 (exit 1 if nothing), or set it. `--mime <type> --file <path>` (repeatable) puts files on it by MIME type, `--mime <type> --out <path>` saves one, `--list` prints the types and sizes |
| `resume-record [--reports] [--json]` | The program's OSC 7577 resume record (exit 1 if none), or every report with its verdict |
| `status [--reports] [--json]` | What the program reports it is doing with OSC 7501, one record per line, root first, with title and msg decoded (exit 1 if none), or every report with its time and verdict |
| `dialog [--json] [--timeout <ms>]`, `dialog choose <path...>`, `dialog cancel` | Wait for and show the file dialog the program opened (osascript, zenity, kdialog), or answer it. See [file dialogs](driving-the-terminal#file-dialogs) |
| `find <text> [--regex]` | Positions in cells and pixels; `--regex` takes a JavaScript regex, with flags (`i`, `m`, `s`, `u`, `v`) at its start, like `(?i)` |
| `info` | JSON with the engine's `pid`, the program's `programPid` (`null` once it exited), sizes and recording state |
| `processes [--json]` | The program and its live descendants, one `pid ppid name` row each, program first |

## Input

| Command | Description |
| --- | --- |
| `type <text> [--delay ms]` | Type text; `\n` presses Enter; `--delay` goes between characters, not after the last |
| `press <keys...> [--count n]` | Press keys |
| `press <key> --down`, `press <key> --up` | Hold a key, and release it later |
| `paste [text]` | Paste text. Without text, press the paste shortcut: a kitty paste event when the program turned on mode 5522, else the clipboard's text |
| `compose <text>`, `compose --end` | Show an input method's uncommitted text at the cursor (the program gets nothing; `press` sends nothing while it lasts, `type` commits); `--end` ends it |
| `click <x> <y>`, `click --cell <col> <row>`, `click --text <text>` | Click; `--right`, `--middle`, `--double`, `--nth` |
| `move`, `drag`, `wheel` | Mouse movement; `drag --steps <n> --duration <ms>` spreads the moves evenly over that time (5ms apart without it); Ctrl-C stops it and releases the button |
| `resize <cols> <rows>` | Resize |
| `font-size <points> [--json]` | Zoom like cmd+plus/minus: the window keeps its pixel size, the cells change size and the grid is recomputed; prints the new grid and cell size |
| `output-delay <ms>` | Apply the program's output this much later than it is read, like a terminal that is behind; `0` catches up |
| `visibility <visible\|hidden>` | Show or hide the terminal: programs with visibility reports on (mode 2033) are told when it changes; rendering and screenshots stay the same |
| `signal <signal>` | Send a signal |
| `theme <name>` | Switch theme |
| `wait <condition>` | `--text`, `--regex`, `--gone`, `--idle`, `--stable`, `--title`, `--exit` |

## Artifacts

| Command | Description |
| --- | --- |
| `screenshot [file] [--no-cursor]` | Save a PNG |
| `record start [file] [--fps <n>]`, `record stop [file]` | Record a video. Several can run at once; stop finishes the given file or the latest started, never the `new --record` video, which finishes on close, and prints how many frames were dropped when the encoder fell behind |
| `profile start [file]`, `profile stop` | Record a profile; stop prints its path and the program's and the terminal's average CPU, memory and, on macOS, wakeups and energy, and the time the terminal spent on the program's output |
| `frames start [--max <n>]`, `frames stop [--json]` | Capture every frame the terminal presents (each synchronized update and output batch); stop prints each one as `--- frame N +<ms>ms` and its text |

## Other

| Command | Description |
| --- | --- |
| `themes [filter]` | List themes |
| `verify <statement>` | [Experimental](verify) AI check |
| `report --pass/--fail <reason>` | Used by agents during `verify` |
| `setup [--yes]` | Install the agent skill |
| `upgrade [--check]` | Upgrade to the latest release |
| `version` | Print the version |
