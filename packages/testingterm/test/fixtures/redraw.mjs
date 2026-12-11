let tick = 0;
process.stdin.setRawMode(true);
process.stdin.on("data", (bytes) => bytes.includes(3) && process.exit(0));
process.stdout.write("\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?25l");
setInterval(() => {
  tick++;
  const { columns, rows } = process.stdout;
  let frame = "\x1b[H";
  for (let r = 0; r < rows; r++) frame += String.fromCharCode(33 + ((r + tick) % 90)).repeat(columns);
  process.stdout.write(frame);
}, 16);
