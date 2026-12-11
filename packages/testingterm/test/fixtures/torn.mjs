const out = (text) => process.stdout.write(text);
const close = process.argv[2] !== "never-close";
process.stdin.setRawMode(true);
out("\x1b[?1049h\x1b[2J\x1b[Hready");
process.stdin.on("data", (key) => {
  if (key[0] === 3) process.exit(0);
  out("\x1b[?2026h\x1b[2J\x1b[HDone");
  if (close) {
    setTimeout(() => {
      for (let row = 2; row <= 5; row++) out(`\x1b[${row};1H\x1b[48;2;20;180;60mrow ${row}\x1b[0m`);
      out("\x1b[?2026l");
    }, 300);
  }
});
