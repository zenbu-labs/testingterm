"use client";

import { memo, useCallback, useEffect, useRef, useState } from "react";
import captured from "./explainer-frames.json";

interface Span {
  text: string;
  col: number;
  fg?: string;
  bg?: string;
  bold?: boolean;
  faint?: boolean;
  inverse?: boolean;
}
type Frame = Span[][];
type Themed = { dark: Frame; light: Frame };

const FRAMES = captured as unknown as Record<"launched" | "slash" | "a" | "ap" | "api" | "enter" | "shipping" | "shipped", Themed>;
const COLS = 72;
const ROWS = 16;
const DEPLOY = captured.deployBox;

const STEPS = [
  // fixme: placeholder copy
  { label: "Ask", start: 0, caption: "You ask a coding agent to change a terminal app. It can edit the code, but it can't see the screen." },
  {
    // fixme: placeholder copy
    label: "Launch",
    start: 4200,
    // fixme: placeholder copy
    caption: "The agent runs a short script. testingterm starts the program on a real pty inside libghostty, Ghostty's terminal core. No window, no display.",
  },
  {
    // fixme: placeholder copy
    label: "Drive",
    start: 9000,
    // fixme: placeholder copy
    caption: "It presses keys, types and clicks like a person. The engine turns each call into the bytes a real terminal sends, and getByText finds the button on screen.",
  },
  {
    // fixme: placeholder copy
    label: "Wait",
    start: 15200,
    // fixme: placeholder copy
    caption: "Waits run inside the engine and resolve the moment the text appears. No sleeps, no polling.",
  },
  {
    // fixme: placeholder copy
    label: "Output",
    start: 20000,
    // fixme: placeholder copy
    caption: "It hands back what an agent can use: pass or fail, the paths, a pixel-exact screenshot and a video of the whole run.",
  },
  {
    // fixme: placeholder copy
    label: "Report",
    start: 25500,
    // fixme: placeholder copy
    caption: "The agent looks at the screenshot and reports back, with the video as proof.",
  },
];
const END = 31500;

const SCRIPT = [
  { text: "testingterm run --video on --out proof -e '", from: 0, to: 0 },
  { text: '  const t = launch("node app.mjs")', from: 5600, to: 7400 },
  { text: '  await expect(t).toHaveText("running")', from: 7400, to: 9000 },
  { text: '  await t.press("/")', from: 9200, to: 10200 },
  { text: '  await t.type("api")', from: 10200, to: 11800 },
  { text: '  await t.press("Enter")', from: 11800, to: 12800 },
  { text: '  await t.getByText("Deploy").click()', from: 12800, to: 15200 },
  { text: '  await expect(t).toHaveText("shipped api")', from: 15200, to: 18600 },
  { text: "  await t.screenshot()'", from: 20000, to: 21000 },
];

const SCREENS: { at: number; frame: keyof typeof FRAMES }[] = [
  { at: 6900, frame: "launched" },
  { at: 9800, frame: "slash" },
  { at: 10700, frame: "a" },
  { at: 11000, frame: "ap" },
  { at: 11300, frame: "api" },
  { at: 12400, frame: "enter" },
  { at: 14700, frame: "shipping" },
  { at: 17800, frame: "shipped" },
];

const KEYS = [
  { at: 9500, key: "/" },
  { at: 10500, key: "a" },
  { at: 10800, key: "p" },
  { at: 11100, key: "i" },
  { at: 12100, key: "⏎" },
];

const NODES = [
  // fixme: placeholder copy
  { name: "agent", sub: "writes the script", x: 9 },
  // fixme: placeholder copy
  { name: "testingterm engine", sub: "pty · libghostty-vt · renderer", x: 50 },
  // fixme: placeholder copy
  { name: "node app.mjs", sub: "your program, unchanged", x: 91 },
];

const TRAVEL = 650;
const PACKETS: { at: number; from: number; to: number; label: string }[] = [
  { at: 5700, from: 0, to: 1, label: "launch()" },
  { at: 6250, from: 1, to: 2, label: "spawn on a pty" },
  { at: 6700, from: 2, to: 1, label: "\\e[?1049h\\e[H…" },
  { at: 7900, from: 1, to: 0, label: '✓ "running"' },
  { at: 9200, from: 0, to: 1, label: 'press("/")' },
  { at: 9500, from: 1, to: 2, label: "/" },
  { at: 10150, from: 0, to: 1, label: 'type("api")' },
  { at: 10600, from: 1, to: 2, label: "a p i" },
  { at: 11800, from: 0, to: 1, label: 'press("Enter")' },
  { at: 12100, from: 1, to: 2, label: "\\r" },
  { at: 13000, from: 0, to: 1, label: 'getByText("Deploy")' },
  { at: 14300, from: 1, to: 2, label: `\\e[<0;${DEPLOY.col + 1};${DEPLOY.row + 1}M` },
  { at: 15300, from: 0, to: 1, label: 'toHaveText("shipped api")' },
  { at: 16000, from: 2, to: 1, label: "redraw" },
  { at: 17100, from: 2, to: 1, label: "redraw" },
  { at: 18100, from: 1, to: 0, label: '✓ "shipped api"' },
  { at: 20100, from: 0, to: 1, label: "screenshot()" },
  { at: 20600, from: 1, to: 0, label: "PNG" },
  { at: 21000, from: 1, to: 0, label: "MP4" },
];

const RESULT = [
  "✓ inline script (1368ms)",
  "    proof/eval-39501/node-grsc-01.png",
  "    proof/eval-39501/node-grsc.mp4",
  "1 passed in 1369ms",
];

function clamp(n: number) {
  return Math.min(1, Math.max(0, n));
}

function progress(t: number, from: number, to: number) {
  return clamp((t - from) / (to - from));
}

function ease(p: number) {
  return 1 - Math.pow(1 - p, 3);
}

function appear(t: number, at: number, ms = 280): React.CSSProperties {
  const p = ease(progress(t, at, at + ms));
  return { opacity: p, transform: `translateY(${(1 - p) * 5}px)`, visibility: p === 0 ? "hidden" : undefined };
}

function stepAt(t: number) {
  let index = 0;
  STEPS.forEach((s, i) => {
    if (t >= s.start) index = i;
  });
  return index;
}

function stepEnd(i: number) {
  return i + 1 < STEPS.length ? STEPS[i + 1].start : END;
}

function shippingFrame(frame: Frame, filled: number): Frame {
  const row = frame[12];
  const fg = row.find((s) => s.text.startsWith("█"))?.fg;
  const rest = row.filter((s) => s.col >= 26);
  return frame.map((r, i) =>
    i === 12
      ? [{ col: 0, text: "  " }, { col: 2, fg, text: "█".repeat(filled) }, { col: 2 + filled, faint: true, text: "░".repeat(24 - filled) }, ...rest]
      : r,
  );
}

function find(frame: Frame, text: string) {
  for (let row = 0; row < frame.length; row++) {
    let line = "";
    for (const span of frame[row]) line = line.padEnd(span.col) + span.text;
    const col = line.indexOf(text);
    if (col >= 0) return { row, col, width: text.length };
  }
  return null;
}

function cellBox(col: number, row: number, width = 1, height = 1): React.CSSProperties {
  return {
    left: `${(col / COLS) * 100}%`,
    top: `${(row / ROWS) * 100}%`,
    width: `${(width / COLS) * 100}%`,
    height: `${(height / ROWS) * 100}%`,
  };
}

const Grid = memo(function Grid({ frame }: { frame: Frame }) {
  return (
    <div className="explainer-grid font-mono" aria-hidden>
      {Array.from({ length: ROWS }, (_, r) => {
        const spans = frame[r] ?? [];
        return (
          <div key={r} className="whitespace-pre">
            {spans.map((s, i) => {
              let fg = s.fg ?? "var(--term-fg)";
              let bg = s.bg;
              if (s.inverse) {
                bg = s.fg ?? "var(--term-fg)";
                fg = s.bg ?? "var(--bg)";
              }
              return (
                <span
                  key={i}
                  style={{
                    color: fg,
                    background: bg,
                    fontWeight: s.bold ? 700 : undefined,
                    opacity: s.faint ? 0.5 : undefined,
                  }}
                >
                  {s.text}
                </span>
              );
            })}
            {spans.length === 0 && " "}
          </div>
        );
      })}
    </div>
  );
});

function Highlight({ t, at, frame, text, label }: { t: number; at: number; frame: Frame; text: string; label: string }) {
  const hit = find(frame, text);
  if (!hit || t < at) return null;
  const p = ease(progress(t, at, at + 320));
  return (
    <div className="pointer-events-none absolute" style={cellBox(hit.col - 0.4, hit.row, hit.width + 0.8)}>
      <div className="absolute inset-0 rounded-[3px] border border-ok bg-ok/10" style={{ opacity: p }} />
      <span
        className="absolute top-full left-0 mt-1 whitespace-nowrap rounded-[3px] bg-ok px-1.5 py-px font-mono text-[10px] leading-[16px] text-bg"
        style={{ opacity: p, transform: `translateY(${(1 - p) * 4}px)` }}
      >
        {label}
      </span>
    </div>
  );
}

function Code({ text }: { text: string }) {
  const parts = text.split(/("[^"]*")/);
  return (
    <>
      {parts.map((part, i) =>
        part.startsWith('"') ? (
          <span key={i} className="text-ok">
            {part}
          </span>
        ) : (
          <span key={i}>{part}</span>
        ),
      )}
    </>
  );
}

function AgentPane({ t, light }: { t: number; light: boolean }) {
  return (
    <div className="flex h-full flex-col justify-end gap-3 overflow-hidden px-4 pt-4 pb-3 font-mono text-[11px] leading-[17px] sm:text-[11.5px]">
      <div style={appear(t, 300)} className="rounded-[4px] bg-panel2 px-2.5 py-1.5 text-text">
        <span className="text-faint">› </span>
        {/* fixme: placeholder copy */}
        add a filter to ship: press / and type to narrow the list
      </div>

      <div style={appear(t, 1300)}>
        <div className="text-text">
          <span className="text-ok">● </span>Update(app.mjs)
        </div>
        <div className="pl-3 text-muted">
          {/* fixme: placeholder copy */}⎿ filter services by name as you type <span className="text-ok">+9</span>{" "}
          <span className="text-[#e5534b]">−2</span>
        </div>
      </div>

      <div style={appear(t, 2600)} className="text-text2">
        <span className="text-ok">● </span>
        {/* fixme: placeholder copy */}
        I can&apos;t see a terminal UI from here, so I&apos;ll run it in testingterm and check the screen.
      </div>

      <div style={appear(t, 4300)}>
        <div className="text-text">
          <span className="text-ok">● </span>Bash
        </div>
        <div className="mt-1 overflow-hidden rounded-[4px] border border-border-soft bg-panel py-1">
          {SCRIPT.map((line, i) => {
            const shown = t >= 4400 + i * 90;
            const active = i > 0 && t >= line.from && t < line.to;
            const done = i > 0 && t >= line.to;
            return (
              <div
                key={i}
                className="relative flex whitespace-pre pr-2 transition-colors duration-200"
                style={{ opacity: shown ? 1 : 0, background: active ? "color-mix(in srgb, var(--ok) 13%, transparent)" : undefined }}
              >
                <span
                  className="w-[18px] shrink-0 text-center"
                  style={{ color: active ? "var(--ok)" : "var(--faint)" }}
                  aria-hidden
                >
                  {active ? "▸" : done ? "✓" : ""}
                </span>
                <span className={i === 0 ? "text-text" : active ? "text-text" : "text-text2"}>
                  <Code text={line.text} />
                </span>
                {active && <span className="absolute inset-y-0 left-0 w-[2px] bg-ok" />}
              </div>
            );
          })}
        </div>
        {t >= 21200 && (
          <div className="mt-1 pl-3">
            {RESULT.map((line, i) => (
              <div key={i} style={appear(t, 21200 + i * 160)} className={`whitespace-pre ${i === 0 ? "text-ok" : "text-muted"}`}>
                {i === 0 ? "⎿ " : "  "}
                {line}
              </div>
            ))}
          </div>
        )}
      </div>

      {t >= 25700 && (
        <div style={appear(t, 25700)}>
          <div className="text-text">
            <span className="text-ok">● </span>Read(proof/eval-39501/node-grsc-01.png)
          </div>
          <div className="mt-1 flex items-center gap-2 pl-3 text-muted">
            ⎿
            {/* eslint-disable-next-line @next/next/no-img-element */}
            <img
              src={light ? "/explainer-light.png" : "/explainer-dark.png"}
              alt=""
              className="h-[34px] rounded-[2px] border border-border"
              style={{ aspectRatio: "1184 / 576" }}
            />
            {/* fixme: placeholder copy */}
            <span>1184×576 image</span>
          </div>
        </div>
      )}

      {t >= 26800 && (
        <div style={appear(t, 26800)} className="text-text">
          <span className="text-ok">● </span>
          {/* fixme: placeholder copy */}
          Done. Typing <span className="text-ok">api</span> narrows the list to one row, and Deploy ships api v2.4.2. I
          checked the screenshot; the video is in proof/.
        </div>
      )}
    </div>
  );
}

function TerminalPane({ t, light }: { t: number; light: boolean }) {
  const theme = light ? "light" : "dark";
  let current: keyof typeof FRAMES | null = null;
  for (const s of SCREENS) if (t >= s.at) current = s.frame;

  let frame = current ? FRAMES[current][theme] : null;
  if (frame && current === "shipping") {
    frame = shippingFrame(frame, 2 + Math.round(ease(progress(t, 14700, 17600)) * 22));
  }

  const artifacts = t >= 21800;
  const flash = t >= 20300 ? 1 - progress(t, 20300, 20750) : 0;
  const spinner = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"[Math.floor(t / 80) % 10];

  const pointerFrom = { col: 44, row: 7 };
  const pointerTo = { col: DEPLOY.col + DEPLOY.width / 2, row: DEPLOY.row + 0.55 };
  const move = ease(progress(t, 13500, 14200));
  const pointer = {
    col: pointerFrom.col + (pointerTo.col - pointerFrom.col) * move,
    row: pointerFrom.row + (pointerTo.row - pointerFrom.row) * move,
  };
  const ripple = progress(t, 14250, 14800);

  return (
    <div className="flex h-full flex-col">
      <div className="flex h-[30px] shrink-0 items-center gap-2 border-b border-border-soft px-3 font-mono text-[10.5px] text-faint">
        <span className="text-text2">{artifacts ? "proof/eval-39501/" : "node app.mjs"}</span>
        <span>·</span>
        {/* fixme: placeholder copy */}
        <span>{artifacts ? "artifacts" : `${COLS}×${ROWS}, headless`}</span>
        <span className="ml-auto flex items-center gap-1.5">
          {t >= 15400 && t < 18000 && (
            <span className="text-text2" style={appear(t, 15400, 200)}>
              <span className="text-ok">{spinner}</span>
              {/* fixme: placeholder copy */} waiting for &quot;shipped api&quot;
            </span>
          )}
          {t >= 18000 && t < 21800 && (
            <span className="text-ok" style={appear(t, 18000, 200)}>
              {/* fixme: placeholder copy */}✓ matched, no sleep
            </span>
          )}
        </span>
      </div>

      <div className="relative flex-1">
        <div
          className="absolute inset-0 px-3 py-3 transition-opacity duration-300"
          style={{ opacity: artifacts ? 0 : 1, visibility: artifacts ? "hidden" : undefined }}
        >
          <div className="relative @container">
            {frame ? (
              <Grid frame={frame} />
            ) : (
              <div className="explainer-grid font-mono" aria-hidden>
                {Array.from({ length: ROWS }, (_, r) => (
                  <div key={r} className="whitespace-pre text-faint">
                    {r === 0 && t >= 6250 ? (
                      <span>
                        {/* fixme: placeholder copy */}
                        spawning on a pty <span className="text-ok">{spinner}</span>
                      </span>
                    ) : (
                      " "
                    )}
                  </div>
                ))}
              </div>
            )}

            {frame && current === "launched" && t < 9000 && (
              // fixme: placeholder copy
              <Highlight t={t} at={7700} frame={frame} text="running" label='toHaveText("running") ✓' />
            )}
            {frame && t >= 13000 && t < 15000 && (
              <div className="pointer-events-none absolute" style={cellBox(DEPLOY.col - 0.3, DEPLOY.row - 0.1, DEPLOY.width + 2.6, 1.2)}>
                <div className="absolute inset-0 rounded-[3px] border border-dashed border-ok" style={{ opacity: ease(progress(t, 13000, 13300)) }} />
                <span
                  className="absolute bottom-full left-0 mb-1 whitespace-nowrap rounded-[3px] bg-ok px-1.5 py-px font-mono text-[10px] leading-[16px] text-bg"
                  style={appear(t, 13050)}
                >
                  getByText(&quot;Deploy&quot;) → col {DEPLOY.col}, row {DEPLOY.row}
                </span>
              </div>
            )}
            {frame && t >= 18000 && (
              // fixme: placeholder copy
              <Highlight t={t} at={18000} frame={frame} text="shipped api" label='toHaveText("shipped api") ✓' />
            )}

            {t >= 13400 && t < 16200 && (
              <div
                className="pointer-events-none absolute"
                style={{ left: `${(pointer.col / COLS) * 100}%`, top: `${(pointer.row / ROWS) * 100}%`, opacity: 1 - progress(t, 15600, 16200) }}
              >
                {ripple > 0 && ripple < 1 && (
                  <span
                    className="absolute top-0 left-0 h-[34px] w-[34px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-ok"
                    style={{ transform: `translate(-50%, -50%) scale(${0.3 + ripple * 0.9})`, opacity: 1 - ripple }}
                  />
                )}
                <svg width="15" height="20" viewBox="0 0 15 20" className="drop-shadow" aria-hidden>
                  <path d="M1 1v15.5l4-3.6 2.7 6.1 2.6-1.1-2.6-6h5.5z" fill="var(--text)" stroke="var(--bg)" strokeWidth="1.2" strokeLinejoin="round" />
                </svg>
              </div>
            )}
          </div>

          <div className="pointer-events-none absolute right-3 bottom-3 flex gap-1.5">
            {KEYS.filter((k) => t >= k.at && t < k.at + 900).map((k) => (
              <kbd
                key={k.at}
                className="grid h-[26px] min-w-[26px] place-items-center rounded-[4px] border border-border bg-panel2 px-1.5 font-mono text-[12px] text-text shadow-sm"
                style={{ ...appear(t, k.at, 120), opacity: Math.min(ease(progress(t, k.at, k.at + 120)), 1 - progress(t, k.at + 650, k.at + 900)) }}
              >
                {k.key}
              </kbd>
            ))}
          </div>

          {flash > 0 && <div className="pointer-events-none absolute inset-0 bg-text" style={{ opacity: flash * 0.35 }} />}
        </div>

        {artifacts && (
          <div className="absolute inset-0 flex flex-col gap-3 p-3" style={appear(t, 21800, 400)}>
            <div className="grid flex-1 grid-cols-1 gap-3 sm:grid-cols-2">
              <figure
                className="flex flex-col gap-1.5 rounded-[5px] border p-2 transition-colors duration-300"
                style={{ borderColor: t >= 25700 ? "var(--ok)" : "var(--border)" }}
              >
                {/* eslint-disable-next-line @next/next/no-img-element */}
                <img
                  src={light ? "/explainer-light.png" : "/explainer-dark.png"}
                  // fixme: placeholder copy
                  alt="Screenshot testingterm took of the ship app after deploying api"
                  className="w-full rounded-[3px] border border-border-soft"
                  style={{ aspectRatio: "1184 / 576" }}
                />
                <figcaption className="flex justify-between font-mono text-[10.5px] text-muted">
                  <span className="text-text2">node-grsc-01.png</span>
                  {/* fixme: placeholder copy */}
                  <span>{t >= 25700 ? "agent reads this" : "PNG, pixel-exact"}</span>
                </figcaption>
              </figure>
              <figure className="flex flex-col gap-1.5 rounded-[5px] border border-border p-2">
                <ArtifactVideo src={light ? "/explainer-light.mp4" : "/explainer-dark.mp4"} />
                <figcaption className="flex justify-between font-mono text-[10.5px] text-muted">
                  <span className="text-text2">node-grsc.mp4</span>
                  {/* fixme: placeholder copy */}
                  <span>the whole run, keys drawn in</span>
                </figcaption>
              </figure>
            </div>
            {/* fixme: placeholder copy */}
            <p className="font-mono text-[10.5px] text-faint" style={appear(t, 22600)}>
              also on request: the screen as text with colors, and a performance profile for Perfetto
            </p>
          </div>
        )}
      </div>
    </div>
  );
}

function ArtifactVideo({ src }: { src: string }) {
  return (
    <video
      key={src}
      src={src}
      autoPlay
      muted
      loop
      playsInline
      className="w-full rounded-[3px] border border-border-soft bg-bg"
      style={{ aspectRatio: "1184 / 576" }}
    />
  );
}

function Pipeline({ t }: { t: number }) {
  const live = PACKETS.filter((p) => t >= p.at && t < p.at + TRAVEL + 150);
  return (
    <div className="relative h-[66px] border-t border-border-soft font-mono">
      <div className="absolute top-[22px] right-[9%] left-[9%] h-px bg-border" />
      {NODES.map((n, i) => {
        const hot = PACKETS.some((p) => p.to === i && t >= p.at + TRAVEL - 60 && t < p.at + TRAVEL + 260);
        return (
          <div key={n.name} className="absolute top-[14px] flex -translate-x-1/2 flex-col items-center" style={{ left: `${n.x}%` }}>
            <span
              className="h-[17px] w-[17px] rounded-full border-2 transition-[background-color,border-color,box-shadow] duration-200"
              style={{
                borderColor: hot ? "var(--ok)" : "var(--border)",
                background: hot ? "var(--ok)" : "var(--bg)",
                boxShadow: hot ? "0 0 0 4px color-mix(in srgb, var(--ok) 20%, transparent)" : undefined,
              }}
            />
            <span className="mt-1.5 whitespace-nowrap text-[10.5px] leading-[14px] text-text2">{n.name}</span>
            <span className="hidden whitespace-nowrap text-[9.5px] leading-[13px] text-faint sm:block">{n.sub}</span>
          </div>
        );
      })}
      {live.map((p) => {
        const k = ease(progress(t, p.at, p.at + TRAVEL));
        const x = NODES[p.from].x + (NODES[p.to].x - NODES[p.from].x) * k;
        const fade = 1 - progress(t, p.at + TRAVEL, p.at + TRAVEL + 150);
        const back = p.to < p.from;
        return (
          <span
            key={p.at}
            className="absolute top-[22px] -translate-x-1/2 -translate-y-1/2 rounded-full border px-2 py-px text-[10px] leading-[15px] whitespace-nowrap"
            style={{
              left: `${x}%`,
              opacity: Math.min(fade, ease(progress(t, p.at, p.at + 120))),
              borderColor: back ? "var(--ok)" : "var(--border)",
              background: back ? "var(--ok)" : "var(--panel2)",
              color: back ? "var(--bg)" : "var(--text)",
            }}
          >
            {back ? "← " : ""}
            {p.label}
            {back ? "" : " →"}
          </span>
        );
      })}
    </div>
  );
}

export default function Explainer() {
  const [t, setT] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [light, setLight] = useState(false);
  const root = useRef<HTMLElement | null>(null);
  const started = useRef(false);
  const clock = useRef({ t: 0, last: 0 });

  useEffect(() => {
    const query = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => setLight(query.matches);
    apply();
    query.addEventListener("change", apply);
    return () => query.removeEventListener("change", apply);
  }, []);

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced) {
      clock.current.t = STEPS[1].start - 1;
      setT(clock.current.t);
      return;
    }
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && !started.current) {
          started.current = true;
          setPlaying(true);
        } else if (!entry.isIntersecting) {
          setPlaying(false);
        }
      },
      { threshold: 0.45 },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    clock.current.last = performance.now();
    const tick = (now: number) => {
      const c = clock.current;
      c.t = Math.min(END, c.t + (now - c.last));
      c.last = now;
      setT(c.t);
      if (c.t >= END) {
        setPlaying(false);
        return;
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  const seek = useCallback((to: number) => {
    clock.current.t = Math.max(0, Math.min(END, to));
    setT(clock.current.t);
  }, []);

  const toggle = useCallback(() => {
    started.current = true;
    if (clock.current.t >= END) seek(0);
    setPlaying((p) => !p);
  }, [seek]);

  const step = stepAt(t);
  const go = (i: number) => {
    started.current = true;
    seek(STEPS[Math.max(0, Math.min(STEPS.length - 1, i))].start);
  };

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === " " || e.key === "k") {
      e.preventDefault();
      toggle();
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      go(step + 1);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      go(t - STEPS[step].start > 1200 ? step : step - 1);
    }
  }

  const ended = t >= END;

  return (
    <figure
      ref={root}
      tabIndex={0}
      onKeyDown={onKeyDown}
      // fixme: placeholder copy
      aria-label="How testingterm works, step by step"
      className="relative left-1/2 w-[min(1040px,calc(100vw-40px))] -translate-x-1/2 focus:outline-none"
    >
      <div className="grid grid-cols-6 gap-1.5">
        {STEPS.map((s, i) => {
          const fill = progress(t, s.start, stepEnd(i));
          return (
            <button
              key={s.label}
              type="button"
              onClick={() => go(i)}
              className="group flex flex-col gap-1.5 pb-2 text-left"
            >
              <span className="h-[2px] w-full overflow-hidden rounded-full bg-border">
                <span className="block h-full bg-ok" style={{ width: `${fill * 100}%` }} />
              </span>
              <span
                className={`font-mono text-[10.5px] transition-colors sm:text-[11px] ${
                  i === step ? "text-text" : "text-faint group-hover:text-text2"
                }`}
              >
                <span className="hidden sm:inline">{i + 1} </span>
                {s.label}
              </span>
            </button>
          );
        })}
      </div>

      <div className="overflow-hidden rounded-[7px] border border-border bg-bg">
        <div className="grid grid-cols-1 md:grid-cols-[minmax(0,0.82fr)_minmax(0,1.18fr)]">
          <div className="flex h-[300px] flex-col border-b border-border-soft md:h-[436px] md:border-r md:border-b-0">
            <div className="flex h-[30px] shrink-0 items-center gap-2 border-b border-border-soft px-3 font-mono text-[10.5px] text-faint">
              {/* fixme: placeholder copy */}
              <span className="text-text2">coding agent</span>
              <span>·</span>
              <span>~/ship</span>
            </div>
            <div className="min-h-0 flex-1">
              <AgentPane t={t} light={light} />
            </div>
          </div>
          <div className="h-[300px] sm:h-[380px] md:h-[436px]">
            <TerminalPane t={t} light={light} />
          </div>
        </div>
        <Pipeline t={t} />
      </div>

      <figcaption className="mt-3 flex items-start gap-3">
        <button
          type="button"
          onClick={toggle}
          // fixme: placeholder copy
          aria-label={playing ? "Pause" : ended ? "Replay" : "Play"}
          className="mt-[1px] grid h-[26px] w-[26px] shrink-0 place-items-center rounded-[4px] border border-border text-text2 transition-colors hover:text-text"
        >
          {playing ? (
            <svg width="8" height="10" viewBox="0 0 8 10" aria-hidden>
              <rect width="2.5" height="10" fill="currentColor" />
              <rect x="5.5" width="2.5" height="10" fill="currentColor" />
            </svg>
          ) : ended ? (
            <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden>
              <path d="M2.5 6a3.5 3.5 0 1 0 1.1-2.55M2.5 1.5v2.2h2.2" />
            </svg>
          ) : (
            <svg width="8" height="10" viewBox="0 0 8 10" aria-hidden>
              <path d="M0 0L8 5L0 10Z" fill="currentColor" />
            </svg>
          )}
        </button>
        <p key={step} className="explainer-caption min-h-[44px] flex-1 text-[13px] leading-[1.7] text-text2" aria-live="polite">
          {STEPS[step].caption}
        </p>
        <div className="flex shrink-0 gap-1">
          <button
            type="button"
            onClick={() => go(t - STEPS[step].start > 1200 ? step : step - 1)}
            // fixme: placeholder copy
            aria-label="Previous step"
            className="grid h-[26px] w-[26px] place-items-center rounded-[4px] border border-border text-muted transition-colors hover:text-text"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden>
              <path d="M6.5 1.5L3 5l3.5 3.5" />
            </svg>
          </button>
          <button
            type="button"
            onClick={() => go(step + 1)}
            // fixme: placeholder copy
            aria-label="Next step"
            className="grid h-[26px] w-[26px] place-items-center rounded-[4px] border border-border text-muted transition-colors hover:text-text"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden>
              <path d="M3.5 1.5L7 5 3.5 8.5" />
            </svg>
          </button>
        </div>
      </figcaption>
    </figure>
  );
}
