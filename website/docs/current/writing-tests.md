---
title: Writing tests
description: Declare test cases, run files, and read the results.
---
<!-- fixme: placeholder copy -->

## Plain scripts and test files

A file run by `testingterm run` can be either:

- **A plain script**: top level code that throws to fail. Good for one scenario.
- **A test file**: several `test()` cases, each with its own terminals.

```js
import { test, expect } from "testingterm";

test("shows help", async ({ launch }) => {
  const term = launch(["mycli", "--help"]);
  await expect(term).toHaveText("Usage:");
  await expect(term).toHaveExited({ code: 0 });
});

test("rejects unknown commands", async ({ launch }) => {
  const term = launch("mycli frobnicate");
  await expect(term).toHaveExited({ code: 2 });
  await expect(term).toHaveText(/unknown command/i, { scrollback: true });
});
```

Terminals started with the `launch` passed to a test close when the test ends, whether it passed or not.

A test belongs to the test file whose top level declared it, so a helper module can declare tests for the files that call it:

```js
// helpers.mjs
import { test, expect } from "testingterm";

export function showsHelp(command) {
  test(`${command} --help`, async ({ launch }) => {
    await expect(launch([command, "--help"])).toHaveText("Usage:");
  });
}
```

```js
// cli.test.mjs
import { showsHelp } from "./helpers.mjs";

showsHelp("mycli");
showsHelp("mycli-admin");
```

Declare every test while the file loads: at its top level (top level `await` is fine), or in a helper it calls there. `run` collects a file's tests when it finishes loading, so a `test()` called later, from a `setTimeout`, a `.then()` or an event handler, or inside another test, never runs. `run` fails the file and names those tests:

```
✗ cli.test.mjs
    1 test never ran: "mycli --version". test() was called after cli.test.mjs finished loading (in a callback, or inside another test). Call test() at the top level of the test file, or in a helper the file calls at its top level.
```

To declare tests from data you load asynchronously, `await` it at the top level first:

```js
const cases = JSON.parse(await fs.promises.readFile("cases.json", "utf8"));
for (const c of cases) test(c.name, async ({ launch }) => { /* ... */ });
```

## Launching programs

`launch(command, options)` returns a `Terminal` right away; you don't need to await it.

- A **string** runs through `sh -c`, so pipes, `&&` and variables work: `launch("ls | wc -l")`.
- An **array** runs the program directly with exact arguments: `launch(["node", "app.mjs", "--flag"])`.
- No command runs your login shell.

Common options:

```js
launch(["node", "app.mjs"], {
  cols: 120,
  rows: 40,
  cwd: "./fixtures/project",
  env: { NO_COLOR: undefined, APP_ENV: "test" },
  isolate: true,
  theme: "light",
  timeout: 10_000,
});
```

`env` values of `undefined` remove the variable. `isolate: true` gives the program an empty `HOME` (and XDG folders) so local config files can't change the result. See the [library API](library-api#launch) for every option.

## Running files

```sh
$ testingterm run tests/menu.test.mjs
$ testingterm run tests
$ testingterm run "tests/**/*.test.mjs"
```

Pass files, directories, or globs. A directory runs every `*.test.*` and `*.spec.*` file inside it (JavaScript or TypeScript), skipping `node_modules` and hidden folders. testingterm expands quoted globs itself, `**` included, so a pattern works the same in every shell and in npm scripts.

| Option | What it does |
| --- | --- |
| `--video on`, `--video retain-on-failure` | Record every terminal, or keep videos only for failures |
| `--retries 2` | Run failed tests again before reporting them |
| `--test-timeout 60000` | Per test timeout (default 30s) |
| `--timeout 10000` | Default timeout for waits and assertions (default 5s) |
| `--workers 4` | How many files run at once (default: CPU count) |
| `--grep "help"` | Only tests whose name matches |
| `--out test-results` | Where artifacts go (default a fresh temp folder) |
| `--json` | Machine readable results |

Arguments after `--` go to every file run, as they would with `node`: inside a file, `process.argv` is `[node, <the file's absolute path>, ...args]`, so `process.argv.slice(2)` and `util.parseArgs()` read them and testingterm's own options never show up there. With `-e`, the file is a temporary one holding the code.

```sh
$ testingterm run record.mjs --video on -- demo.mp4 --fast
```

```js
// record.mjs: process.argv.slice(2) is ["demo.mp4", "--fast"]
const [out, ...flags] = process.argv.slice(2);
```

When several files run at once, `process.argv[1]` is still the path of the file whose code is running, in its tests and the callbacks it starts too, and so is `argv` in a file's own `import { argv } from "node:process"`. Two things are shared, since every file runs in one process: a helper module several files import evaluates once, so its `import { argv }` is not per file (read `process.argv` there instead), and a test file that another file imports runs its top level as part of the importer, as with `node`, so there it sees the importer's path.

TypeScript files work too: Node strips the types when it loads them.

## Reading results

```text
✓ tests/cli.test.mjs › shows help (258ms)
✗ tests/tui.test.mjs › clicking a task toggles it (5104ms)
    expected the terminal to show "1 of 3 done" within 5000ms

    screen:
      tasks  0 of 3 done
      ...
    artifacts:
      test-results/tui.test/.../node-xh64-failure.png
      test-results/tui.test/.../node-xh64-failure.txt

1 passed, 1 failed in 5.4s
```

When a test fails, testingterm saves a screenshot and the full scrollback of the terminal that failed, and prints the screen in the error. Exit code is 1 when anything failed.

## Per test options

```js
test("slow import", async ({ launch }) => { /* ... */ }, { timeout: 60_000, retries: 1 });
test.only("focus on this one", async () => {});
test.skip("not yet", async () => {});
```

The test context also has `name` and `artifacts` (the folder for this test's files).
