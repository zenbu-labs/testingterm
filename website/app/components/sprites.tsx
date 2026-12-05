export type Rows = string[];

export const GLYPHS: Record<string, Rows> = {
  "/": ["    #", "   # ", "  #  ", " #   ", "#    "],
  a: [" ### ", "    #", " ####", "#   #", " ####"],
  enter: ["    #", "    #", " #  #", "#####", " #   "],
};

export function Sprite({ rows, x = 0, y = 0 }: { rows: Rows; x?: number; y?: number }) {
  const rects: React.ReactNode[] = [];
  rows.forEach((row, r) => {
    let c = 0;
    while (c < row.length) {
      const ch = row[c];
      if (ch === " ") {
        c++;
        continue;
      }
      let end = c + 1;
      while (end < row.length && row[end] === ch) end++;
      rects.push(<rect key={`${r}-${c}`} x={x + c} y={y + r} width={end - c} height={1} className={`px-${ch}`} />);
      c = end;
    }
  });
  return <>{rects}</>;
}

export function frame(w: number, h: number, fill: string): Rows {
  return Array.from({ length: h }, (_, r) =>
    r === 0 || r === h - 1 ? "o".repeat(w) : "o" + fill.repeat(w - 2) + "o",
  );
}

export function windowRows(w: number, h: number, lights = true): Rows {
  return Array.from({ length: h }, (_, r) => {
    if (r === 0 || r === 4 || r === h - 1) return "o".repeat(w);
    if (r >= 1 && r <= 3) {
      const bar = "w".repeat(w - 2).split("");
      if (r === 2 && lights) {
        bar[1] = "r";
        bar[3] = "y";
        bar[5] = "e";
      }
      return "o" + bar.join("") + "o";
    }
    return "o" + "s".repeat(w - 2) + "o";
  });
}

export function keyRows(glyph: Rows): Rows {
  const rows = frame(9, 9, "l");
  return rows.map((row, r) => {
    if (r < 2 || r > 6) return row;
    const g = glyph[r - 2].replace(/#/g, "o").replace(/ /g, "l");
    return row.slice(0, 2) + g + row.slice(7);
  });
}


export const PHOTO: Rows = [
  "oooooooooooooo",
  "ollllllllllllo",
  "olllllllllYYlo",
  "olllllllllYYlo",
  "ollllGlllllllo",
  "olllGGGllllllo",
  "ollGGGGGllBllo",
  "olGGGGGGGBBBlo",
  "oGGGGGGGBBBBBo",
  "oooooooooooooo",
];

export const FILM: Rows = [
  "oooooooooooooo",
  "oslslslslslslo",
  "oooooooooooooo",
  "oRRRRGGGGBBBBo",
  "oRRRRGGGGBBBBo",
  "oRRRRGGGGBBBBo",
  "oooooooooooooo",
  "oslslslslslslo",
  "oooooooooooooo",
];

export const DOC: Rows = [
  "oooooooooo ",
  "ollllllllo ",
  "olttttttlo ",
  "ollllllllo ",
  "olttttlllo ",
  "ollllllllo ",
  "olttttttlo ",
  "ollllllllo ",
  "olttttlllo ",
  "ollllllllo ",
  "oooooooooo ",
];

export const CURSOR: Rows = ["o     ", "oo    ", "olo   ", "ollo  ", "olllo ", "olloo ", "o lo  ", "   o  "];

export const CHECK: Rows = ["       l", "      ll", "l    ll ", "ll  ll  ", " llll   ", "  ll    "];

export const KEYBOARD: Rows = [
  "oooooooooooooooooooo",
  "olwlwlwlwlwlwlwlwlwo",
  "owlwlwlwlwlwlwlwlwlo",
  "olwlwlwlwlwlwlwlwlwo",
  "owwwwllllllllllwwwwo",
  "oooooooooooooooooooo",
];

export const MOUSE: Rows = [" ooo ", "olglo", "ooooo", "olllo", "olllo", " ooo "];


function LogoLayers() {
  const shape = (
    <>
      <rect x="3" y="3" width="26" height="21" rx="4" />
      <path d="M9 10.5 L13 13.5 L9 16.5" />
      <path d="M15.5 17 H21.5" />
    </>
  );
  return (
    <g fill="none" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <g className="logo-r" transform="translate(-1.7 -0.4)">{shape}</g>
      <g className="logo-g">{shape}</g>
      <g className="logo-b" transform="translate(1.7 0.4)">{shape}</g>
    </g>
  );
}

export function LogoMark({ className = "" }: { className?: string }) {
  return (
    <svg viewBox="-1 -1 34 29" className={`logo-rgb ${className}`} aria-hidden>
      <LogoLayers />
    </svg>
  );
}

export function LogoIcon({ x, y, size }: { x: number; y: number; size: number }) {
  return (
    <svg x={x} y={y} width={size} height={(size * 29) / 34} viewBox="-1 -1 34 29" className="logo-rgb" aria-hidden>
      <LogoLayers />
    </svg>
  );
}

export type Face = "normal" | "chad" | "reading" | "up" | "strain";


export function robot(eye: number, face: Face = "normal"): Rows {
  const rows: string[][] = Array.from({ length: 16 }, () => Array(16).fill(" "));
  const set = (c: number, r: number, ch: string) => {
    rows[r][c] = ch;
  };
  set(7, 0, "l");
  set(7, 1, "o");
  for (let c = 2; c <= 13; c++) {
    set(c, 2, "o");
    set(c, 10, "o");
  }
  for (let r = 3; r <= 9; r++) {
    set(2, r, "o");
    set(13, r, "o");
    for (let c = 3; c <= 12; c++) set(c, r, "l");
  }
  if (face === "normal") {
    for (const c of [5, 6, 9, 10]) {
      set(c + eye, 5, "s");
      set(c + eye, 6, "s");
    }
    for (let c = 6; c <= 9; c++) set(c, 8, "s");
  } else if (face === "up") {
    for (const c of [5, 6, 9, 10]) {
      set(c, 4, "s");
      set(c, 5, "s");
    }
    for (let c = 7; c <= 8; c++) set(c, 8, "s");
  } else if (face === "strain") {
    set(4, 4, "s");
    set(5, 5, "s");
    set(4, 6, "s");
    set(11, 4, "s");
    set(10, 5, "s");
    set(11, 6, "s");
    for (let c = 6; c <= 9; c++) set(c, 8, "s");
  } else if (face === "reading") {
    for (const c of [5, 6, 9, 10]) set(c, 6, "s");
    for (let c = 6; c <= 8; c++) set(c, 8, "s");
  }
  for (let c = 6; c <= 9; c++) set(c, 11, "o");
  for (let r = 12; r <= 14; r++) {
    set(4, r, "o");
    set(11, r, "o");
    for (let c = 5; c <= 10; c++) set(c, r, "w");
  }
  set(6, 13, "R");
  set(7, 13, "G");
  set(8, 13, "B");
  for (let c = 4; c <= 11; c++) set(c, 15, "o");
  return rows.map((r) => r.join(""));
}

export const GHOST: Rows = [
  "   oooooo   ",
  "  ollllllo  ",
  " ollllllllo ",
  "ollllllllllo",
  "ollssllssllo",
  "ollssllssllo",
  "ollllllllllo",
  "ollllllllllo",
  "ollllllllllo",
  "ollllllllllo",
  "ollllllllllo",
  "olloolloollo",
  " oo  oo  oo ",
];
