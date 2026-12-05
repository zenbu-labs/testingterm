const DIACRITICS = [0x0305, 0x030d, 0x030e, 0x0310, 0x0312, 0x033d, 0x033e, 0x033f];
const id = 42;
const mode = process.argv[2] ?? "image";
const shapes = {
  image: { width: 120, height: 60, cols: 6, rows: 3, opaque: (x, width) => x < width / 2 },
  missing: { cols: 6, rows: 3 },
  dot: { width: 1, height: 1, cols: 6, rows: 3, opaque: () => true },
  divider: { width: 96, height: 1, cols: 8, rows: 1, opaque: () => true },
};
const { width, height, cols, rows, opaque } = shapes[mode];

const out = [];
out.push("\x1b[2J\x1b[H");
out.push(`placeholder grid: ${mode}\r\n`);
if (width) {
  const pixels = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) pixels.set([220, 40, 40, opaque(x, width) ? 255 : 0], (y * width + x) * 4);
  }
  const chunks = pixels.toString("base64").match(/.{1,4096}/g);
  chunks.forEach((chunk, index) => {
    const more = index < chunks.length - 1 ? 1 : 0;
    const head = index === 0 ? `a=T,q=2,f=32,s=${width},v=${height},i=${id},U=1,c=${cols},r=${rows},m=${more}` : `m=${more}`;
    out.push(`\x1b_G${head};${chunk}\x1b\\`);
  });
}
for (let row = 0; row < rows; row++) {
  out.push(`\x1b[38;5;${id}m`);
  for (let col = 0; col < cols; col++) out.push(String.fromCodePoint(0x10eeee, DIACRITICS[row], DIACRITICS[col]));
  out.push("\x1b[39m\r\n");
}
out.push("ready\r\n");
process.stdout.write(out.join(""));
setTimeout(() => process.exit(0), 10000);
