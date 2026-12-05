const GLYPHS: Record<string, string[]> = {
  p: ["....", "....", "####", "#..#", "#..#", "#..#", "####", "#...", "#..."],
  i: ["#", ".", "#", "#", "#", "#", "#", ".", "."],
  x: [".....", ".....", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", ".....", "....."],
  e: ["....", "....", "####", "#..#", "####", "#...", "####", "....", "...."],
  l: ["#.", "#.", "#.", "#.", "#.", "#.", "##", "..", ".."],
  g: ["....", "....", "####", "#..#", "#..#", "#..#", "####", "...#", "####"],
  u: ["....", "....", "#..#", "#..#", "#..#", "#..#", "####", "....", "...."],
};
const LETTERS = [
  { letter: "p" },
  { letter: "i" },
  { letter: "x" },
  { letter: "e" },
  { letter: "l" },
  { letter: "g", color: "var(--r)" },
  { letter: "u", color: "var(--g)" },
  { letter: "i", color: "var(--b)" },
];

function PixelguiLogo() {
  let width = 0;
  const cells: { x: number; y: number; color?: string }[] = [];
  for (const { letter, color } of LETTERS) {
    const glyph = GLYPHS[letter];
    glyph.forEach((row, y) => {
      for (let x = 0; x < row.length; x++) if (row[x] === "#") cells.push({ x: width + x, y, color });
    });
    width += glyph[0].length + 1;
  }
  return (
    <svg viewBox={`0 0 ${width - 1} 9`} className="w-[62%]" fill="currentColor" shapeRendering="crispEdges" role="img" aria-label="pixelgui">
      {cells.map(({ x, y, color }) => (
        <rect key={`${x}-${y}`} x={x + 0.06} y={y + 0.06} width={0.88} height={0.88} fill={color} />
      ))}
    </svg>
  );
}

const PROJECTS = [
  {
    name: "pixelgui",
    repo: "https://github.com/zenbu-labs/terminal-browser/tree/main/pixel",
    // fixme: placeholder copy
    description: "Graphical apps in the terminal",
    media: null,
  },
  {
    name: "terminal-browser",
    repo: "https://github.com/zenbu-labs/terminal-browser",
    // fixme: placeholder copy
    description: "A real browser inside your terminal",
    media: { src: "/used-by/browser.mp4", poster: "/used-by/browser-poster.jpg" },
  },
  {
    name: "terminal-code",
    repo: "https://github.com/zenbu-labs/terminal-code",
    // fixme: placeholder copy
    description: "VS Code inside your terminal",
    media: { src: "/used-by/vscode.mp4", poster: "/used-by/vscode-poster.jpg" },
  },
];

export default function UsedBy() {
  return (
    <div className="grid grid-cols-1 gap-5 sm:grid-cols-3">
      {PROJECTS.map((p) => (
        <a key={p.name} href={p.repo} target="_blank" rel="noreferrer" className="group flex flex-col">
          <div className="grid aspect-[16/10] place-items-center overflow-hidden border border-border bg-panel text-text transition-colors group-hover:border-faint">
            {p.media ? (
              <video src={p.media.src} poster={p.media.poster} autoPlay muted loop playsInline className="h-full w-full object-cover" />
            ) : (
              <PixelguiLogo />
            )}
          </div>
          <span className="mt-2.5 text-[12.5px] text-text">{p.name}</span>
          <span className="text-[11.5px] leading-[1.5] text-faint">{p.description}</span>
        </a>
      ))}
    </div>
  );
}
