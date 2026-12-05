let n = 0;
process.stdin.setRawMode(true);
process.stdout.write("\x1b[?2031h\x1b[?996n");
process.stdin.on("data", (data) => {
  const text = data.toString("latin1");
  if (text === "s") return process.stdout.write("\x1b[?996n");
  if (text === "u") return process.stdout.write("\x1b[?2031lunsubscribed\r\n");
  process.stdout.write(`${++n}: ${text.replaceAll("\x1b", "ESC")}\r\n`);
});
setTimeout(() => process.exit(0), 10000);
