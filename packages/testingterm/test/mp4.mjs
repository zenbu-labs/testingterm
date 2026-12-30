import fs from "node:fs";

const type = (buffer, at) => buffer.toString("latin1", at + 4, at + 8);

function boxes(buffer, start, end) {
  const found = [];
  for (let at = start; at + 8 <= end; ) {
    const size = buffer.readUInt32BE(at);
    if (size < 8) throw new Error(`${type(buffer, at)} box with size ${size} at ${at}: 64-bit and to-the-end boxes are not supported`);
    found.push({ type: type(buffer, at), start: at + 8, end: at + size });
    at += size;
  }
  return found;
}

function child(buffer, box, ...path) {
  for (const type of path) box = boxes(buffer, box.start, box.end).find((b) => b.type === type);
  return box;
}

// The video track's size, timescale (testingterm writes it as the fps), sample count and length, read from the MP4's boxes.
export function mp4(file) {
  const buffer = fs.readFileSync(file);
  const moov = boxes(buffer, 0, buffer.length).find((b) => b.type === "moov");
  const mdia = child(buffer, moov, "trak", "mdia");
  const mdhd = child(buffer, mdia, "mdhd");
  const timescale = buffer.readUInt32BE(mdhd.start + (buffer[mdhd.start] === 1 ? 20 : 12));
  const stbl = child(buffer, mdia, "minf", "stbl");
  const stts = child(buffer, stbl, "stts");
  let samples = 0;
  let units = 0;
  for (let i = 0, n = buffer.readUInt32BE(stts.start + 4); i < n; i++) {
    const count = buffer.readUInt32BE(stts.start + 8 + i * 8);
    samples += count;
    units += count * buffer.readUInt32BE(stts.start + 12 + i * 8);
  }
  const tkhd = child(buffer, moov, "trak", "tkhd");
  const [width, height] = [8, 4].map((back) => buffer.readUInt32BE(tkhd.end - back) / 65536);
  return { width, height, timescale, samples, durationMs: (units * 1000) / timescale };
}
