import { CURSOR, FILM, GHOST, KEYBOARD, PHOTO, Sprite, windowRows } from "./sprites";

function Tile({ children, label, sub }: { children: React.ReactNode; label: string; sub: string }) {
  return (
    <figure className="flex flex-col">
      <svg viewBox="0 0 48 28" className="block w-full" shapeRendering="crispEdges" aria-hidden>
        {children}
      </svg>
      <figcaption className="mt-3 font-mono text-[12px] leading-[1.6]">
        <span className="text-text">{label}</span>
        <span className="mt-1 block text-[11.5px] text-muted">{sub}</span>
      </figcaption>
    </figure>
  );
}

export function Tiles() {
  return (
    <div className="grid grid-cols-1 gap-x-10 gap-y-12 sm:grid-cols-2">
      <Tile
        // fixme: placeholder copy
        label="Full terminal control"
        // fixme: placeholder copy
        sub="Press keys, type, paste, click and drag, the way a person would."
      >
        <Sprite rows={windowRows(26, 18)} x={11} y={0} />
        <Sprite rows={["llllll", "llllll"]} x={15} y={10} />
        <g className="px-click">
          <Sprite rows={CURSOR} x={19} y={9} />
        </g>
        <Sprite rows={KEYBOARD} x={14} y={21} />
        {[
          { x: 18, y: 22, c: "R" },
          { x: 25, y: 23, c: "G" },
          { x: 21, y: 24, c: "B" },
        ].map((key, i) => (
          <rect key={i} x={key.x} y={key.y} width={1} height={1} className={`px-key px-${key.c}`} style={{ animationDelay: `${i * 0.4}s` }} />
        ))}
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="Capture what's happening"
        // fixme: placeholder copy
        sub="Save pixel-exact screenshots and an MP4 of the whole run."
      >
        <Sprite rows={windowRows(20, 14)} x={6} y={7} />
        <Sprite rows={["llllll", "", "gggggggggg", "", "ggggggg"]} x={9} y={13} />
        <g className="px-flash">
          <rect x={7} y={8} width={18} height={12} className="px-l" />
        </g>
        <g className="px-frame">
          {[
            [3, 4, 4, 1], [3, 4, 1, 4],
            [25, 4, 4, 1], [28, 4, 1, 4],
            [3, 23, 4, 1], [3, 20, 1, 4],
            [25, 23, 4, 1], [28, 20, 1, 4],
          ].map(([x, y, w, h], i) => (
            <rect key={i} x={x} y={y} width={w} height={h} className="px-l" />
          ))}
        </g>
        <g className="px-at-16">
          <Sprite rows={PHOTO} x={32} y={4} />
        </g>
        <g className="px-at-22">
          <Sprite rows={FILM} x={32} y={15} />
        </g>
      </Tile>

      <Tile
        label="Built on libghostty"
        sub="Powered by Ghostty's terminal core"
      >
        <Sprite rows={windowRows(26, 20)} x={2} y={4} />
        <Sprite rows={["llllll", "", "gggggggggggg", "", "ggggggg"]} x={5} y={11} />
        <g className="px-haunt">
          <Sprite rows={GHOST} x={31} y={7} />
        </g>
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="Read terminal state"
        // fixme: placeholder copy
        sub="Get the screen back as plain text, with the cursor and every color."
      >
        <g className="px-show-a">
          <Sprite rows={windowRows(30, 22, false)} x={9} y={3} />
          <text x={22} y={6.25} className="window-title">
            zsh
          </text>
        </g>
        <g className="px-show-b">
          <Sprite rows={["G tttttttt", "", "RRRR ttttttt", "", "BBBBBBBBBBBB", "", "G l"]} x={12} y={11} />
        </g>
        <g className="px-show-c">
          <Sprite rows={["t tttttttt", "", "tttt ttttttt", "", "tttttttttttt", "", "t"]} x={12} y={11} />
        </g>
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="Profile your app"
        // fixme: placeholder copy
        sub="Record output timing, CPU and memory so your agent can find what's slow."
      >
        <Sprite rows={["o".repeat(34)]} x={7} y={24} />
        {[
          { x: 10, h: 8 },
          { x: 18, h: 16 },
          { x: 26, h: 11 },
          { x: 34, h: 19 },
        ].map((bar, i) => (
          <g key={i} className="px-grow" style={{ animationDelay: `${i * 0.2}s` }}>
            <rect x={bar.x} y={24 - bar.h} width={5} height={bar.h} className={["px-g", "px-R", "px-G", "px-B"][i]} />
          </g>
        ))}
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="Simulate any terminal"
        // fixme: placeholder copy
        sub="Imitate xterm, tmux, Apple Terminal or a basic 16 color terminal."
      >
        <Sprite rows={windowRows(20, 14, false)} x={2} y={1} />
        <text x={4} y={4.25} className="window-title">
          xterm
        </text>
        <Sprite rows={["llll", "", "ggggggggg"]} x={4} y={7} />
        <Sprite rows={windowRows(20, 14, false)} x={15} y={7} />
        <text x={17} y={10.25} className="window-title">
          tmux
        </text>
        <Sprite rows={["ggggg o", "      o", "ggg   o"]} x={17} y={13} />
        <rect x={16} y={18} width={18} height={1} className="px-G" />
        <Sprite rows={windowRows(20, 14).map((row) => row.replace(/s/g, "l"))} x={28} y={13} />
        <text x={35.5} y={16.25} className="window-title">
          Terminal
        </text>
        <Sprite rows={["oooo", "", "ttttttttt", "", "tttttt"]} x={30} y={19} />
      </Tile>
    </div>
  );
}
