// Counts the reads a bracketed paste arrives in, reading in a tight blocking loop so reads merge as little as they can.
import { execFileSync } from "node:child_process";
import fs from "node:fs";

execFileSync("stty", ["raw", "-echo"], { stdio: ["inherit", "ignore", "ignore"] });
process.stdout.write("\x1b[?2004hready\r\n");
const buffer = Buffer.alloc(1 << 20);
let reads = 0;
let bytes = 0;
let tail = "";
while (tail !== "\x1b[201~") {
  const n = fs.readSync(0, buffer);
  reads++;
  bytes += n;
  tail = (tail + buffer.toString("latin1", Math.max(0, n - 6), n)).slice(-6);
}
fs.writeSync(1, `pasted ${bytes} bytes in ${reads} reads\r\n`);
execFileSync("stty", ["sane"], { stdio: ["inherit", "ignore", "ignore"] });
setTimeout(() => {}, 60000);
