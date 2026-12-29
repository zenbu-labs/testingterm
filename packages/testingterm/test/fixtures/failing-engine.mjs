#!/usr/bin/env node
import net from "node:net";

const config = JSON.parse(process.argv[process.argv.indexOf("--config") + 1]);
net
  .createServer((socket) => {
    socket.once("data", () => {
      process.stderr.write("testingterm-engine: failed to openpty\n");
      process.exit(1);
    });
  })
  .listen(config.listen, () => process.stdout.write("listening\n"));
