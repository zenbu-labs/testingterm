process.stdin.setRawMode(true);
process.stdout.write("\x1b[?1000h\x1b[?1006hready\r\n");
let first;
let reads = 0;
process.stdin.on("data", (data) => {
  first ??= performance.now();
  const events = [...data.toString("latin1").matchAll(/\x1b\[<(\d+);\d+;\d+([Mm])/g)].map(([, button, kind]) => `${kind === "M" ? "press" : "release"}${button}`);
  const rest = data.toString("latin1").replace(/\x1b\[<\d+;\d+;\d+[Mm]/g, "");
  process.stdout.write(`read ${++reads} at ${Math.round(performance.now() - first)}: ${[...events, rest].filter(Boolean).join(" ")}\r\n`);
});
