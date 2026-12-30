---
title: Environment variables
description: Settings that apply without changing code.
---
<!-- fixme: placeholder copy -->

| Variable | Effect |
| --- | --- |
| `TESTINGTERM_HEADED=1` | Open a window for every terminal |
| `TESTINGTERM_TITLE_BAR=1` | Draw the window title above the grid for every terminal |
| `TESTINGTERM_SLOW_MO` | Milliseconds to wait after every action |
| `TESTINGTERM_VIDEO` | `on`, `off` or `retain-on-failure` |
| `TESTINGTERM_PROFILE=1` | Record a profile for every terminal |
| `TESTINGTERM_TIMEOUT` | Default timeout for waits and assertions, in milliseconds |
| `TESTINGTERM_THEME` | Default theme for every terminal |
| `TESTINGTERM_CAPABILITIES` | Default capabilities preset for every terminal |
| `TESTINGTERM_ARTIFACTS` | Folder for artifacts |
| `TESTINGTERM_ID` | The terminal that CLI commands act on |
| `TESTINGTERM_AGENT` | `claude` or `codex` for `verify` |
| `TESTINGTERM_GHOSTTY_CONFIG_DIRS` | Where `theme: "ghostty"` looks for Ghostty config, instead of the usual places |
| `TESTINGTERM_DEBUG=1` | Print engine timing and logs to stderr |
| `TESTINGTERM_ENGINE` | Path to a `testingterm-engine` binary to use instead of the bundled one |
| `TESTINGTERM_HEADED_ENGINE` | The same for `testingterm-engine-headed`, used by headed terminals |
| `npm_config_registry` | The registry a missing engine is downloaded from (default `https://registry.npmjs.org`; npm sets it for scripts it runs) |
| `TESTINGTERM_CHANNEL` | Release channel `upgrade` follows (`stable` or `alpha`) |

Programs inside the terminal see `TERM` (`xterm-256color` by default, see [capabilities](capabilities)), `COLORTERM=truecolor`, `TERM_PROGRAM=testingterm`, and `LANG=en_US.UTF-8` when you have no locale set. `OSC7577_TOKEN` is removed, or set to a fresh token with the [`programResume` capability](capabilities#program-resume-osc-7577). `PATH` starts with the folder of testingterm's `osascript`, `zenity` and `kdialog` stand-ins, which is also in `TESTINGTERM_FILE_PICKER`, and `TESTINGTERM_FILE_PICKER_SOCKET` is how they reach the terminal (see [file dialogs](driving-the-terminal#file-dialogs)).
