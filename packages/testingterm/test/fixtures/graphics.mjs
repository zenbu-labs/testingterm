const duration = Number(process.argv[2] ?? 1000);
const mode = process.argv[3];
const frame = (v) => Buffer.from(Array.from({ length: 16 * 16 }, () => [v, 255 - v, 128]).flat()).toString("base64");
process.stdout.write("go\r\n\x1b[?25l\x1b[2;1H");
if (mode === "placeholder") process.stdout.write("\x1b[38;5;1m\u{10eeee}̅̅\x1b[39m\x1b[2;1H");
let i = 0;
const timer = setInterval(() => {
  const v = mode === "same" ? 0 : (i++ * 40) % 256;
  const place = mode === "placeholder" ? "U=1,c=1,r=1" : "C=1";
  process.stdout.write(`\x1b_Ga=T,f=24,s=16,v=16,i=1,q=2,${place};${frame(v)}\x1b\\`);
}, 50);
setTimeout(() => {
  clearInterval(timer);
  process.stdout.write("\x1b[4;1Hdone\r\n");
}, duration);
setTimeout(() => process.exit(0), duration + 5000);
