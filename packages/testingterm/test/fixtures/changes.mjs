// "n" redraws "count: N" 30ms later, with a new title, clipboard and cursor row. "f" shows "flash N" for 10ms, 100ms later.
const out = (s) => process.stdout.write(s);
let count = 0;
let flashes = 0;
process.stdin.setRawMode(true);
out("\x1b[2J\x1b[Hcount: 0");
process.stdin.on("data", (data) => {
  for (const key of data.toString()) {
    if (key === "n") {
      setTimeout(() => {
        count++;
        out(`\x1b]2;count ${count}\x07\x1b]52;c;${Buffer.from(`copy ${count}`).toString("base64")}\x07\x1b[2J\x1b[Hcount: ${count}\x1b[${(count % 4) + 2};1H`);
      }, 30);
    }
    if (key === "f") {
      const n = ++flashes;
      setTimeout(() => {
        out(`\x1b[2J\x1b[Hflash ${n}`);
        setTimeout(() => out(`\x1b[2J\x1b[Hidle ${n}`), 10);
      }, 100);
    }
  }
});
setTimeout(() => process.exit(0), 20000);
