const out = (s) => process.stdout.write(s);
let waiting = null;
process.stdin.setRawMode(true);
out("first line\r\nsecond line\r\nready\r\n");
process.stdin.on("data", (data) => {
  const text = data.toString("latin1");
  const reply = /\x1b\]52;[^;]*;([^\x07\x1b]*)/.exec(text);
  if (reply && waiting) {
    clearTimeout(waiting);
    waiting = null;
    return out(`pasted: ${JSON.stringify(Buffer.from(reply[1], "base64").toString())}\r\n`);
  }
  if (text === "c") out("\x1b]52;c;\x07cleared\r\n");
  if (text === "y") out(`\x1b]52;c;${Buffer.from("second line").toString("base64")}\x07copied\r\n`);
  if (text === "p") {
    out("\x1b]52;c;?\x07");
    waiting = setTimeout(() => out("no reply\r\n"), 300);
  }
});
setTimeout(() => process.exit(0), 10000);
