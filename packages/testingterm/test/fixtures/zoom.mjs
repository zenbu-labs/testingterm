process.stdin.setRawMode(true);
let reports = 0;
let buffer = "";
const ask = () => process.stdout.write("\x1b[14t\x1b[16t");
process.stdin.on("data", (data) => {
  buffer += data.toString();
  const text = buffer.match(/\x1b\[4;(\d+);(\d+)t/);
  const cell = buffer.match(/\x1b\[6;(\d+);(\d+)t/);
  if (!text || !cell) return;
  buffer = "";
  reports++;
  const [cols, rows] = process.stdout.getWindowSize();
  process.stdout.write(`\x1b[2J\x1b[H#${reports} grid ${cols}x${rows} cell ${cell[2]}x${cell[1]} text ${text[2]}x${text[1]}`);
});
process.on("SIGWINCH", ask);
ask();
