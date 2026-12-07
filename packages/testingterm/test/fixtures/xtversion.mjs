process.stdin.setRawMode(true);
process.stdout.write("\x1b[>0q\x1b[c");
let got = "";
process.stdin.on("data", (data) => {
  got += data.toString("latin1");
  if (!/\x1b\[\?[\d;]*c/.test(got)) return;
  const reply = /\x1bP>\|(.*?)\x1b\\/.exec(got);
  process.stdout.write(reply ? `xtversion: ${JSON.stringify(reply[1])}\r\n` : "xtversion: none\r\n");
});
setTimeout(() => process.exit(0), 10000);
