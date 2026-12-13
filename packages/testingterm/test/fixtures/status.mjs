// Reports what it is doing with OSC 7501 the way pixel's setStatus writes it; keys move it along.
const out = (s) => process.stdout.write(s);
const b64 = (text) => Buffer.from(text).toString("base64");
const status = (body, end = "\x1b\\") => out(`\x1b]7501;${body}${end}`);
process.stdin.setRawMode(true);
status(`state=working:app=demo:progress=40:title=${b64("Fix the bug")}`);
status("state=working:id=agents/a1:app=demo", "\x07");
out("working 40%\r\n");
process.stdin.on("data", (data) => {
  const key = data.toString();
  if (key === "n") {
    status(`state=blocked:app=demo:kind=permission:msg=${b64("Run ls?")}`);
    out("Allow ls? (y)\r\n");
  }
  if (key === "y") {
    status("state=clear:id=agents/a1");
    status("state=done:app=demo");
    out("done\r\n");
  }
  if (key === "x") {
    status("state=busy");
    out("sent a bad report\r\n");
  }
  if (key === "q") process.exit(0);
});
setTimeout(() => process.exit(0), 10000);
