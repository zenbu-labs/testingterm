const mode = process.argv[2];
process.stdin.setRawMode(true);
process.stdout.write(`${mode === "late" ? "\x1b[?1000h" : "\x1b[?1003h\x1b[?1006h"}\x1b[2J\x1b[Hdrag me\r\n`);
let start = 0;
let last = 0;
let from = "";
let pressedAt = 0;
let pasting = "";
const gaps = [];
const arrived = [];
const pressed = (x, y) => {
  if (mode === "exit") process.exit(0);
  if (mode === "late") process.stdout.write("\x1b[?1002h\x1b[?1006h");
  if (mode === "paste") process.stdout.write("\x1b[?2004h");
  start = last = performance.now();
  pressedAt = Date.now();
  from = `${x},${y}`;
  gaps.length = 0;
  arrived.length = 0;
  process.stdout.write("\x1b[3;1Hbutton held\r\n");
};
process.stdin.on("data", (data) => {
  const text = data.toString("latin1");
  for (const [, b, x, y] of text.matchAll(/\x1b\[M([\s\S])([\s\S])([\s\S])/g)) {
    if (b === " ") pressed(x.charCodeAt(0) - 32, y.charCodeAt(0) - 32);
  }
  for (const [, b, x, y, kind] of text.matchAll(/\x1b\[<(\d+);(\d+);(\d+)([Mm])/g)) {
    const now = performance.now();
    if (kind === "M" && b === "0") {
      pressed(x, y);
    } else if (kind === "M" && b === "32") {
      gaps.push(Math.round(now - last));
      arrived.push(Date.now() - pressedAt);
      last = now;
    } else if (kind === "m") {
      process.stdout.write(`\x1b[2;1H\x1b[Jmoves ${gaps.length} took ${Math.round(now - start)} from ${from} to ${x},${y} gaps ${gaps.join(",")}\r\n\x1b[6;1Harrived ${pressedAt} ${arrived.join(",")} up ${Date.now() - pressedAt}`);
    }
  }
  // A bracketed paste is three writes (marker, text, marker), which can arrive in separate reads.
  pasting += text;
  const pasted = pasting.match(/\x1b\[200~(.*)\x1b\[201~/);
  if (pasted) {
    pasting = "";
    process.stdout.write(`\x1b[4;1Hbracketed paste: ${pasted[1]}\r\n`);
  }
  if (data[0] === 3) process.exit(0);
  if (!text.includes("\x1b")) process.stdout.write(`\x1b[5;1Hkey ${text}\r\n`);
});
