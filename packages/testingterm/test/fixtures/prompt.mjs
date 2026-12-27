// A one-line prompt: what it reads is echoed after "> ", and Enter prints the line as "sent: ...".
process.stdin.setRawMode(true);
let line = "";
const prompt = () => process.stdout.write(`\r\x1b[2K> ${line}`);
process.stdout.write("Enter sends the message\r\n");
prompt();
process.stdin.on("data", (data) => {
  for (const ch of data.toString()) {
    if (ch === "\r") {
      process.stdout.write(`\r\n  sent: ${line}\r\n`);
      line = "";
    } else if (ch === "\x7f") line = [...line].slice(0, -1).join("");
    else if (ch === "\x03") process.exit(0);
    else line += ch;
  }
  prompt();
});
