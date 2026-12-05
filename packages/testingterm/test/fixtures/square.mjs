const square = ([r, g, b]) => {
  const data = Buffer.from(Array.from({ length: 40 * 40 }, () => [r, g, b]).flat()).toString("base64");
  process.stdout.write(`\x1b[H\x1b_Ga=T,f=24,s=40,v=40,q=2,C=1;${data}\x1b\\`);
};
process.stdin.setRawMode(true);
process.stdout.write("\x1b[?25l");
square([220, 30, 30]);
process.stdin.on("data", (key) => {
  if (String(key) === "g") setTimeout(() => square([30, 200, 30]), 300);
});
setTimeout(() => process.exit(0), 10000);
