const services = [
  { name: "api", status: "running", version: "2.4.1" },
  { name: "web", status: "running", version: "2.4.0" },
  { name: "worker", status: "stopped", version: "2.3.9" },
  { name: "billing", status: "running", version: "1.9.2" },
];
const buttons = ["Deploy", "Logs", "Quit"];
const BUTTON_ROW = 10;
let selected = 0;
let query = "";
let searching = false;
let progress = -1;
let done = "";

const out = (s) => process.stdout.write(s);
const esc = (code, s) => `\x1b[${code}m${s}\x1b[0m`;
const width = () => process.stdout.columns || 72;
const height = () => process.stdout.rows || 16;

function visible() {
  return services.filter((s) => s.name.includes(query));
}

function bar(n) {
  const filled = Math.round(n * 24);
  return esc("32", "█".repeat(filled)) + esc("2", "░".repeat(24 - filled));
}

function draw() {
  const list = visible();
  if (selected >= list.length) selected = Math.max(0, list.length - 1);
  const lines = [];
  const running = services.filter((s) => s.status === "running").length;
  const right = `● ${running} of ${services.length} up`;
  lines.push(` ${esc("1;36", "▍ ship")}${" ".repeat(Math.max(1, width() - 8 - right.length - 1))}${esc("32", right)}`);
  lines.push(esc("2", " " + "─".repeat(width() - 2)));
  const cursor = searching ? esc("7", " ") : "";
  lines.push(`  ${esc("2", "filter")}  ${query}${cursor}${!query && !searching ? esc("2", "press /") : ""}`);
  lines.push("");
  list.forEach((s, i) => {
    const active = i === selected;
    const dot = s.status === "running" ? esc("32", "●") : esc("31", "●");
    const row = `${active ? "›" : " "} ${s.name.padEnd(10)} ${dot} ${s.status.padEnd(9)} ${esc("2", "v" + s.version)}`;
    lines.push(active ? `  ${esc("1", row)}` : `  ${row}`);
  });
  if (list.length === 0) lines.push(esc("2", "  nothing matches"));
  while (lines.length < BUTTON_ROW) lines.push("");
  lines.push("  " + buttons.map((b) => (b === "Deploy" ? esc("1;30;46", ` ${b} `) : esc("7", ` ${b} `))).join("  "));
  lines.push("");
  if (progress >= 0) lines.push(`  ${bar(progress)} ${esc("2", `shipping ${list[selected]?.name}`)}`);
  else if (done) lines.push(`  ${esc("32", "✓")} ${done}`);
  out("\x1b[H\x1b[2J" + lines.join("\r\n"));
  out(`\x1b[${height()};1H${esc("2", " ↑↓ move   / filter   enter ship   click a button")}`);
}

function deploy() {
  const target = visible()[selected];
  if (!target || progress >= 0) return;
  progress = 0;
  done = "";
  const tick = setInterval(() => {
    progress = Math.min(1, progress + 0.08);
    if (progress >= 1) {
      clearInterval(tick);
      progress = -1;
      const [a, b, c] = target.version.split(".").map(Number);
      target.version = `${a}.${b}.${c + 1}`;
      target.status = "running";
      done = `shipped ${target.name} v${target.version}`;
    }
    draw();
  }, 70);
}

function quit() {
  out("\x1b[?1000l\x1b[?1006l\x1b[?1049l\x1b[?25h");
  process.exit(0);
}

function clickAt(col, row) {
  if (row !== BUTTON_ROW) {
    const index = row - 4;
    if (index >= 0 && index < visible().length) selected = index;
    return draw();
  }
  let x = 2;
  for (const b of buttons) {
    const w = b.length + 2;
    if (col >= x && col < x + w) {
      if (b === "Deploy") return deploy();
      if (b === "Quit") return quit();
    }
    x += w + 2;
  }
}

process.stdin.setRawMode(true);
process.stdin.resume();
out("\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h\x1b]0;ship\x07");
draw();

process.stdin.on("data", (data) => {
  const text = data.toString("utf8");
  const mouse = /\x1b\[<(\d+);(\d+);(\d+)([Mm])/.exec(text);
  if (mouse) {
    if (mouse[1] === "0" && mouse[4] === "M") clickAt(Number(mouse[2]) - 1, Number(mouse[3]) - 1);
    return;
  }
  if (text === "\x03") quit();
  if (searching) {
    if (text === "\r" || text === "\x1b") searching = false;
    else if (text === "\x7f") query = query.slice(0, -1);
    else if (/^[\w-]+$/.test(text)) query += text;
    return draw();
  }
  if (text === "/") searching = true;
  else if (text === "\x1b[A" || text === "k") selected = Math.max(0, selected - 1);
  else if (text === "\x1b[B" || text === "j") selected = Math.min(visible().length - 1, selected + 1);
  else if (text === "\r") return deploy();
  else if (text === "q") quit();
  draw();
});
process.stdout.on("resize", draw);
