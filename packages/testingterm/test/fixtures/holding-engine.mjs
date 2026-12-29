#!/usr/bin/env node
// Answers like the engine but never closes its side of a connection.
import fs from "node:fs";
import net from "node:net";

const config = JSON.parse(process.argv[process.argv.indexOf("--config") + 1]);
fs.writeFileSync(process.env.PID_OUT, String(process.pid));
net
  .createServer({ allowHalfOpen: true }, (socket) => {
    socket.on("error", () => {});
    socket.on("data", (line) => socket.write(`${JSON.stringify({ id: JSON.parse(String(line)).id, ok: true, programPid: 1 })}\n`));
  })
  .listen(config.listen, () => process.stdout.write("listening\n"));
