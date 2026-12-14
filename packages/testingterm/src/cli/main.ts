#!/usr/bin/env node
import module from "node:module";

(module as unknown as { enableCompileCache?: () => void }).enableCompileCache?.();

// When the reader of the output goes away (`testingterm run … | head -1`), stop quietly like other Unix tools: write
// nothing more, let the terminals this process started close and write their artifacts, then exit 141 (128 + SIGPIPE).
// Output that is a socket (Node's piped stdio on macOS is a socketpair) can report it as ENOTCONN or ECONNRESET.
const READER_GONE = new Set(["EPIPE", "ENOTCONN", "ECONNRESET"]);
let readerGone = false;
const onOutputError = (error: NodeJS.ErrnoException) => {
  if (!READER_GONE.has(error.code ?? "")) throw error;
  if (readerGone) return;
  readerGone = true;
  const discard = (() => true) as typeof process.stdout.write;
  process.stdout.write = discard;
  process.stderr.write = discard;
  void import("../engine.ts")
    .then(({ endEngines }) => endEngines())
    .finally(() => process.exit(141));
};
process.stdout.on("error", onOutputError);
process.stderr.on("error", onOutputError);

const argv = process.argv.slice(2);
const command = argv[0];

const help = () => import("./help.ts");

async function main(): Promise<number> {
  if (!command || command === "help" || command === "--help" || command === "-h") {
    const { commandHelp, rootHelp } = await help();
    const topic = command === "help" ? argv[1] : undefined;
    process.stdout.write((topic && commandHelp(topic)) || rootHelp());
    return 0;
  }
  if (command === "--version" || command === "-v" || command === "version") {
    const { version } = await import("../paths.ts");
    process.stdout.write(`${version()}\n`);
    return 0;
  }
  const rest = argv.slice(1);
  // What follows -- belongs to the program or script, not to testingterm.
  const own = () => (rest.includes("--") ? rest.slice(0, rest.indexOf("--")) : rest);
  const idAt = own().indexOf("--id");
  if (idAt !== -1 && own()[idAt + 1] !== undefined && command !== "run") {
    process.env.TESTINGTERM_ID = rest[idAt + 1];
    rest.splice(idAt, 2);
  }
  if (own().includes("--help") || own().includes("-h")) {
    const text = (await help()).commandHelp(command);
    if (text) {
      process.stdout.write(text);
      return 0;
    }
  }
  const { Args, UsageError } = await import("./args.ts");
  try {
    const args = new Args(rest);
    switch (command) {
      case "run":
        return await (await import("./run.ts")).runCommand(args);
      case "setup":
        return await (await import("./setup.ts")).setupCommand(args);
      case "upgrade":
        return await (await import("./upgrade.ts")).upgradeCommand(args);
      case "verify":
        return await (await import("./verify.ts")).verifyCommand(args);
      default: {
        const commands = await import("./commands.ts");
        const handler = commands.COMMANDS[command];
        if (!handler) {
          // fixme: placeholder copy
          process.stderr.write(`testingterm: unknown command ${command}\n\n${(await help()).rootHelp()}`);
          return 2;
        }
        return await handler(args);
      }
    }
  } catch (error) {
    if (error instanceof UsageError) {
      process.stderr.write(`testingterm ${command}: ${error.message}\n\n${(await help()).commandHelp(command) ?? ""}`);
      return 2;
    }
    const screen = (error as { screen?: string }).screen;
    process.stderr.write(`testingterm ${command}: ${(error as Error).message}\n${screen ? `\nscreen:\n${screen}\n` : ""}`);
    return 1;
  }
}

main().then(
  (code) => {
    process.exitCode = code;
  },
  (error) => {
    process.stderr.write(`testingterm: ${(error as Error).stack ?? error}\n`);
    process.exitCode = 1;
  },
);
