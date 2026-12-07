const sync = process.argv[2] !== "plain";
const frame = (body) => process.stdout.write(sync ? `\x1b[?2026h${body}\x1b[?2026l` : body);
process.stdin.setRawMode(true);
process.stdout.write("\x1b[2J\x1b[H" + "row: ok\r\n");
process.stdin.on("data", (key) => {
  if (key[0] === 3) process.exit(0);
  frame("\x1b[H\x1b[2K\x1b[48;2;200;30;40mrow: WRAPPED\x1b[0m");
  setTimeout(() => frame(`\x1b[H\x1b[2Krow: ok ${key}`), 16);
});
