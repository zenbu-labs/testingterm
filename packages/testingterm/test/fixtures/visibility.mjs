process.stdin.setRawMode(true);
let n = 0;
if (process.argv[2] !== "--off") process.stdout.write("\x1b[?2033h");
process.stdout.write("ready\r\n");
process.stdin.on("data", (data) => {
  const text = data.toString("latin1");
  if (text === "q") return process.stdout.write("\x1b[?998n");
  for (const [, state] of text.matchAll(/\x1b\[\?999;(\d)n/g)) process.stdout.write(`${++n}: ${state === "1" ? "visible" : state === "2" ? "HIDDEN" : state}\r\n`);
  if (!/\x1b\[\?999/.test(text)) process.stdout.write(`other: ${text.replaceAll("\x1b", "ESC")}\r\n`);
});
setTimeout(() => process.exit(0), 10000);
