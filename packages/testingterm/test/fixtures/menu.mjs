const items = ["Open project", "Run tests", "Deploy", "Quit"];
let selected = 0;
let message = "";
const out = (s) => process.stdout.write(s);
const rows = () => process.stdout.rows || 30;

function draw() {
  out("\x1b[H\x1b[2J");
  out("\x1b[1;36m  testingterm demo menu\x1b[0m\r\n\r\n");
  items.forEach((item, i) => {
    const active = i === selected;
    out(`${active ? "\x1b[7m" : ""}  ${active ? "›" : " "} ${item.padEnd(16)}\x1b[0m\r\n`);
  });
  out(`\r\n  \x1b[2m↑/↓ or j/k to move, enter to pick, click works too\x1b[0m\r\n`);
  if (message) out(`\r\n  \x1b[32m${message}\x1b[0m\r\n`);
  out(`\x1b[${rows()};1H\x1b[2mselected: ${items[selected]}\x1b[0m`);
}

function pick() {
  if (items[selected] === "Quit") {
    out("\x1b[?1000l\x1b[?1006l\x1b[?1049l\x1b[?25h");
    process.stdout.write("bye\n");
    process.exit(0);
  }
  message = `You picked ${items[selected]}`;
  draw();
}

process.stdin.setRawMode(true);
process.stdin.resume();
out("\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h");
process.title = "menu";
out("\x1b]0;demo menu\x07");
draw();

process.stdin.on("data", (data) => {
  const text = data.toString("latin1");
  const mouse = /\x1b\[<(\d+);(\d+);(\d+)([Mm])/.exec(text);
  if (mouse) {
    const [, button, , y, kind] = mouse;
    const row = Number(y) - 1;
    const index = row - 2;
    if (button === "0" && kind === "M" && index >= 0 && index < items.length) {
      selected = index;
      pick();
    }
    return;
  }
  if (text === "\x03") process.exit(130);
  if (text === "\x1b[A" || text === "k") selected = (selected + items.length - 1) % items.length;
  else if (text === "\x1b[B" || text === "j") selected = (selected + 1) % items.length;
  else if (text === "\r") return pick();
  draw();
});
process.stdout.on("resize", draw);
