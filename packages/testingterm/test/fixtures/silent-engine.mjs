#!/usr/bin/env node
// Binds its socket like the engine but never says it is listening, and ignores SIGTERM, like an engine stuck at startup.
import fs from "node:fs";
import net from "node:net";

const config = JSON.parse(process.argv[process.argv.indexOf("--config") + 1]);
process.on("SIGTERM", () => {});
fs.rmSync(config.listen, { force: true });
net.createServer().listen(config.listen, () => {
  fs.writeFileSync(process.env.PID_OUT, String(process.pid));
  process.stderr.write("testingterm-engine: stuck before listening\n");
});
