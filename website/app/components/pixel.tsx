import { CHECK, CURSOR, DOC, FILM, GLYPHS, PHOTO, Sprite, keyRows, windowRows } from "./sprites";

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
        label="drive"
        // fixme: placeholder copy
        sub="Press keys, type, paste, click and drag, the way a person would."
      >
        <Sprite rows={windowRows(26, 20)} x={20} y={4} />
        <Sprite rows={["llllll", "llllll"]} x={24} y={18} />
        <g className="px-hop">
          <Sprite rows={keyRows(GLYPHS.a)} x={4} y={10} />
        </g>
        <g className="px-click">
          <Sprite rows={CURSOR} x={28} y={17} />
        </g>
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="read"
        // fixme: placeholder copy
        sub="Get the screen back as plain text, with the cursor and every color."
      >
        <Sprite rows={windowRows(24, 20)} x={2} y={4} />
        <Sprite rows={["gggggggggg", "", "gggggg", "", "gggggggggggg"]} x={5} y={11} />
        <Sprite rows={["  o ", "oooo", "  o "]} x={28} y={12} />
        <g className="px-at-04">
          <Sprite rows={DOC} x={34} y={7} />
        </g>
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="wait"
        // fixme: placeholder copy
        sub="Wait for text or a steady screen; it resolves the moment it shows up."
      >
        <Sprite rows={windowRows(28, 20)} x={4} y={4} />
        <g className="px-at-08">
          <Sprite rows={["llllllllllll"]} x={7} y={12} />
        </g>
        <g className="px-at-12">
          <Sprite rows={CHECK} x={36} y={11} />
        </g>
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="capture"
        // fixme: placeholder copy
        sub="Save pixel-exact screenshots and an MP4 of the whole run."
      >
        <Sprite rows={PHOTO} x={6} y={8} />
        <Sprite rows={FILM} x={26} y={9} />
      </Tile>

      <Tile
        // fixme: placeholder copy
        label="profile"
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
        label="simulate any terminal"
        // fixme: placeholder copy
        sub="Imitate xterm, tmux, Apple Terminal and more."
      >
        <Sprite rows={windowRows(22, 14)} x={4} y={3} />
        <Sprite rows={windowRows(22, 14)} x={12} y={8} />
        <Sprite rows={windowRows(22, 14)} x={20} y={13} />
      </Tile>
    </div>
  );
}
