// Turns on kitty key events (all keys, with releases) and quits as soon as ctrl+c goes down, leaving them on unless "tidy" is passed.
process.stdin.setRawMode(true);
process.stdout.write("\x1b[>27uapp running\r\n");
process.stdin.on("data", (data) => {
  if (!data.includes("\x1b[99;5u")) return;
  process.stdout.write(`${process.argv[2] === "tidy" ? "\x1b[<u" : ""}app quit\r\n`, () => process.exit(0));
});
