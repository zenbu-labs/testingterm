#!/usr/bin/env node
// Starts like the engine, then panics with a long backtrace in the middle of the first press, the way a crashed engine leaves a CLI request.
import fs from "node:fs";
import net from "node:net";

const config = JSON.parse(process.argv[process.argv.indexOf("--config") + 1]);
fs.rmSync(config.listen, { force: true });
net
  .createServer((socket) => {
    let buffer = "";
    socket.on("data", (chunk) => {
      buffer += chunk;
      for (let end = buffer.indexOf("\n"); end !== -1; end = buffer.indexOf("\n")) {
        const request = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        if (request.op === "press") {
          const backtrace = Array.from({ length: 400 }, (_, i) => `  ${i}: testingterm_core::frame_${i}\n             at ./crates/core/src/engine.rs:${i}:1\n`).join("");
          process.stderr.write(`thread 'main' (6207336) panicked at crates/core/src/input.rs:1:1:\nthe pty went away\nstack backtrace:\n${backtrace}note: Some details are omitted, run with \`RUST_BACKTRACE=full\` for a verbose backtrace.\n`);
          process.exit(101);
        }
        socket.write(`${JSON.stringify({ id: request.id, ok: true, programPid: null })}\n`);
      }
    });
  })
  .listen(config.listen, () => process.stdout.write("listening\n"));
