"use client";

import { useEffect, useRef, useState } from "react";
import { CHECK, DOC, FILM, KEYBOARD, LogoIcon, MOUSE, PHOTO, CURSOR, Sprite, robot, type Rows, windowRows } from "./sprites";

const START = -0.6;
const END = 11.4;
const FPS = 12;

const RX = 6;
const RY = 10;
const KX = 2;
const KY = 29;
const MX = 24;
const MY = 29;
const TX = 56;
const TY = 4;

const FLIGHT: [number, number][] = [
  [30, 27],
  [55, 18],
];
const SLOW = 1.6;
const ITEMS = [14, 20, 11, 17];
const DELIVER: [number, number][] = [
  [118, 26],
  [118, 43],
  [14, 43],
  [14, 37],
];

const PACKETS = [
  { at: 0.1, color: "R" },
  { at: 0.5, color: "G" },
  { at: 0.9, color: "B" },
  { at: 1.5, color: "l" },
  { at: 8.5, color: "G" },
  { at: 8.8, color: "B" },
];
const TRAVEL = 0.6;

// One [from, to] range of scene time per narration line; a narrated player stretches each over its line's audio.
export const SEGMENTS: [number, number][] = [
  [-1, -1],
  [0, 2.2],
  [2.2, 3.6],
  [3.6, 5.8],
  [5.8, 7.0],
  [7.0, 8.4],
  [8.4, 10.4],
  [10.4, 10.4],
];

type Phase = "idle" | "drive" | "terminal" | "outputs" | "deliver" | "review" | "aha" | "fix" | "done";

function phaseAt(t: number): Phase {
  if (t < 0) return "idle";
  if (t < 2.2) return "drive";
  if (t < 3.6) return "terminal";
  if (t < 4.6) return "outputs";
  if (t < 5.8) return "deliver";
  if (t < 7.0) return "review";
  if (t < 8.4) return "aha";
  if (t < 10.4) return "fix";
  return "done";
}

const LIT: Record<Phase, string[]> = {
  idle: ["agent", "cable", "terminal", "outputs"],
  drive: ["agent", "cable"],
  terminal: ["terminal"],
  outputs: ["outputs"],
  deliver: [],
  review: ["agent"],
  aha: ["agent", "terminal"],
  fix: ["agent", "cable", "terminal"],
  done: ["agent", "cable", "terminal", "outputs"],
};

const BULB: Rows = ["  ooo  ", " oYYYo ", "oYYYYYo", "oYYYYYo", " oYYYo ", "  oYo  ", "  ooo  ", "  ooo  "];
const RAYS: [number, number][] = [
  [-2, 2],
  [-3, 2],
  [8, 2],
  [9, 2],
  [3, -2],
  [-1, -1],
  [7, -1],
];

const MINI_PHOTO: Rows = ["ooooo", "oGGYo", "oGBBo", "ooooo"];
const MINI_FILM: Rows = ["ooooo", "oRGBo", "oRGBo", "ooooo"];
const MINI_DOC: Rows = ["oooo", "olto", "olto", "oooo"];

function progress(t: number, a: number, b: number) {
  return Math.min(1, Math.max(0, (t - a) / (b - a)));
}

function along(points: [number, number][], p: number): [number, number] {
  const lengths = points.slice(1).map((pt, i) => Math.abs(pt[0] - points[i][0]) + Math.abs(pt[1] - points[i][1]));
  let left = p * lengths.reduce((a, b) => a + b, 0);
  for (let i = 0; i < lengths.length; i++) {
    if (left <= lengths[i]) {
      const [x0, y0] = points[i];
      const [x1, y1] = points[i + 1];
      const k = lengths[i] === 0 ? 0 : left / lengths[i];
      return [Math.round(x0 + (x1 - x0) * k), Math.round(y0 + (y1 - y0) * k)];
    }
    left -= lengths[i];
  }
  return points[points.length - 1];
}

function line(x0: number, y0: number, x1: number, y1: number): [number, number][] {
  const points: [number, number][] = [];
  const steps = Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0));
  for (let i = 0; i <= steps; i++) {
    points.push([Math.round(x0 + ((x1 - x0) * i) / steps), Math.round(y0 + ((y1 - y0) * i) / steps)]);
  }
  return points;
}


function Thought({ text }: { text: string }) {
  const w = Math.round(text.length * 1.85 + 4);
  return (
    <g>
      <rect x={21} y={1} width={w} height={7} className="px-o" />
      <rect x={22} y={2} width={w - 2} height={5} className="px-l" />
      <rect x={20} y={9} width={2} height={2} className="px-l" />
      <rect x={18} y={11} width={1} height={1} className="px-l" />
      <text x={21 + w / 2} y={5.6} textAnchor="middle" className="thought">
        {text}
      </text>
    </g>
  );
}

function thoughtAt(t: number) {
  // fixme: placeholder copy
  if (t >= 0.2 && t < 1.3) return "type type type";
  // fixme: placeholder copy
  if (t >= 1.4 && t < 2.2) return "aaand click";
  // fixme: placeholder copy
  if (t >= 2.4 && t < 3.5) return "let's see…";
  // fixme: placeholder copy
  if (t >= 4.7 && t < 5.7) return "ooh, files";
  // fixme: placeholder copy
  if (t >= 6.3 && t < 7.0) return "#$@&%*!";
  // fixme: placeholder copy
  if (t >= 7.0 && t < 8.4) return "oh! the click!";
  // fixme: placeholder copy
  if (t >= 8.4 && t < 9.7) return "fixing it…";
  if (t >= 9.7) return "I <3 testingterm";
  return null;
}

function Frame({ t, tick, allLit = false }: { t: number; tick: number; allLit?: boolean }) {
  const phase = phaseAt(t);

  const typing = (t >= 0 && t < 1.3) || (t >= 8.4 && t < 9.1);
  const mousing = t >= 1.2 && t < 2.2;
  const reviewing = phase === "review" || phase === "aha";
  const bulb = phase === "aha";
  const chad = t >= 9.7;

  const eye = phase === "review" ? [-1, 0, 1, 0][Math.floor(tick / 4) % 4] : 0;
  const handBob = typing && tick % 2 === 0 ? -1 : 0;
  const mouseShift = mousing ? Math.round(progress(t, 1.2, 1.45) * 2) : 0;
  const clicked = t >= 1.5 && t < 1.65;

  const typed = [2.2, 2.35, 2.5].filter((at) => t >= at).length;
  const pointer = progress(t, 2.5, 2.9);
  const pointerX = Math.round(TX + 20 + pointer * 18);
  const pointerY = Math.round(TY + 20 + pointer * 8);
  const selection = Math.min(typed, 2);
  const toggled = typed >= 3;
  const buttonFlash = (t >= 2.9 && t < 3.05) || (t >= 9.1 && t < 9.25);

  const rerunning = t >= 9.1 && t < 9.3;
  const fixed = t >= 9.3;
  const bugRow = t >= 3.1 && !rerunning && !fixed;
  const bugWidth = phase === "aha" && tick % 4 < 2 ? 46 : 48;

  const ejectX = (start: number, final: number, at: number) => Math.round(start + (final - start) * progress(t, at, at + 0.3));
  const outputsVisible = phase === "outputs";
  const delivering = phase === "deliver";
  const deliverP = progress(t, 4.6, 5.6);

  const lit = (area: string) => (allLit || LIT[phase].includes(area) ? 1 : 0.4);

  return (
    <>
      <g opacity={lit("cable")}>
        {PACKETS.map((pk) => {
          const p = progress(t, pk.at, pk.at + TRAVEL);
          if (p <= 0 || p >= 1) return null;
          const [x, y] = along(FLIGHT, p);
          return <rect key={pk.at} x={x} y={y - 1} width={2} height={2} className={`px-${pk.color}`} />;
        })}
      </g>

      <g opacity={lit("outputs")}>
        {outputsVisible && (
          <>
            <Sprite rows={PHOTO} x={ejectX(90, 106, 3.6)} y={3} />
            <Sprite rows={FILM} x={ejectX(90, 106, 3.85)} y={15} />
            <Sprite rows={DOC} x={ejectX(90, 124, 4.1)} y={8} />
          </>
        )}
        {t >= 9.7 && <Sprite rows={CHECK} x={110} y={14} />}
      </g>

      <g opacity={lit("terminal")}>
        <Sprite rows={windowRows(46, 32, false)} x={TX} y={TY} />
        <LogoIcon x={TX + 15} y={TY + 0.9} size={3.4} />
        <text x={TX + 19.4} y={TY + 3.25} className="window-title">
          testingterm
        </text>
        <Sprite rows={["l".repeat(10)]} x={TX + 3} y={TY + 6} />
        <Sprite rows={["g".repeat(5)]} x={TX + 38} y={TY + 6} />
        <rect x={TX + 1} y={TY + 8} width={44} height={1} className="px-w" />
        {!rerunning && <rect x={TX + 1} y={TY + 9 + selection * 3} width={44} height={3} className="px-w" />}
        {!rerunning &&
          ITEMS.map((w, i) => (
            <g key={i}>
              <Sprite rows={[i === 2 && toggled ? "ll" : "gg"]} x={TX + 3} y={TY + 10 + i * 3} />
              <Sprite rows={["t".repeat(w)]} x={TX + 7} y={TY + 10 + i * 3} />
            </g>
          ))}
        {bugRow && <Sprite rows={["R".repeat(bugWidth)]} x={TX + 3} y={TY + 23} />}
        {fixed && <Sprite rows={["ll " + "g".repeat(18)]} x={TX + 3} y={TY + 23} />}
        <rect x={TX + 1} y={TY + 27} width={44} height={3} className="px-w" />
        <Sprite rows={["ggg g gggg g ggg"]} x={TX + 3} y={TY + 28} />
        <Sprite rows={[(buttonFlash ? "l" : "g").repeat(7)]} x={TX + 36} y={TY + 28} />
        {t >= 2.5 && t < 3.6 && <Sprite rows={CURSOR} x={pointerX} y={pointerY} />}
      </g>

      <g opacity={lit("agent")}>
        {bulb && <Sprite rows={BULB} x={RX + 4} y={1} />}
        {bulb &&
          tick % 3 !== 0 &&
          RAYS.map(([dx, dy], i) => <rect key={i} x={RX + 4 + dx} y={1 + dy + 1} width={1} height={1} className="px-Y" />)}
        <Sprite rows={robot(eye, chad ? "chad" : "normal")} x={RX} y={RY} />
        {chad && (
          <image href="/chad.png" x={RX + 3} y={RY + 3} width={10} height={7} preserveAspectRatio="xMidYMid slice" />
        )}
        {thoughtAt(t) && <Thought text={thoughtAt(t)!} />}
        <Sprite rows={KEYBOARD} x={KX} y={KY} />
        {typing && (
          <rect x={KX + 1 + ((tick * 5) % 18)} y={KY + 1 + (tick % 3)} width={1} height={1} className={`px-${["R", "G", "B"][tick % 3]}`} />
        )}
        <Sprite rows={MOUSE} x={MX + mouseShift} y={MY} />
        {clicked && <rect x={MX + mouseShift + 2} y={MY + 1} width={1} height={1} className="px-l" />}
        {reviewing ? (
          <>
            <Sprite rows={DOC} x={RX + 3} y={RY + 12} />
            {bulb && <Sprite rows={["RRRR"]} x={RX + 5} y={RY + 18} />}
            <Sprite rows={["ll"]} x={RX + 1} y={RY + 16} />
            <Sprite rows={["ll"]} x={RX + 14} y={RY + 16} />
          </>
        ) : (
          <>
            {line(RX + 3, RY + 13, RX, KY - 2 + handBob).map(([x, y]) => (
              <rect key={`l${x}-${y}`} x={x} y={y} width={1} height={1} className="px-o" />
            ))}
            <rect x={RX - 1} y={KY - 1 + handBob} width={2} height={1} className="px-l" />
            {line(RX + 12, RY + 13, MX + mouseShift + 2, MY - 2).map(([x, y]) => (
              <rect key={`r${x}-${y}`} x={x} y={y} width={1} height={1} className="px-o" />
            ))}
            <rect x={MX + mouseShift + 1} y={MY - 1} width={3} height={1} className="px-l" />
          </>
        )}
      </g>

      {delivering &&
        [MINI_PHOTO, MINI_FILM, MINI_DOC].map((mini, i) => {
          const [x, y] = along(DELIVER, Math.max(0, deliverP - i * 0.05));
          return <Sprite key={i} rows={mini} x={x - 2} y={y - 2} />;
        })}

    </>
  );
}

export function Scene({
  t,
  tick,
  allLit = false,
  className = "block w-full",
}: {
  t: number;
  tick: number;
  allLit?: boolean;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 140 48"
      className={className}
      shapeRendering="crispEdges"
      role="img"
      // fixme: placeholder copy
      aria-label="An agent types and clicks in a terminal app; the terminal returns a screenshot, a video and text; the agent reviews them, spots a layout bug, fixes it and the test passes"
    >
      <Frame t={t} tick={tick} allLit={allLit} />
    </svg>
  );
}

const STEPS = [
  // fixme: placeholder copy
  { from: START, to: 3.6, label: "The agent types and clicks into testingterm" },
  // fixme: placeholder copy
  { from: 3.6, to: 5.8, label: "testingterm returns back a screenshot, video, and full terminal state" },
  // fixme: placeholder copy
  { from: 5.8, to: 7.0, label: "The agent reviews them" },
  // fixme: placeholder copy
  { from: 7.0, to: 8.4, label: "The agent spots a layout bug" },
  // fixme: placeholder copy
  { from: 8.4, to: 10.4, label: "The agent fixes the code and reruns the test" },
  // fixme: placeholder copy
  { from: 10.4, to: END, label: "The test passes" },
];

export default function HeroScene() {
  const [time, setTime] = useState({ t: START, tick: 0 });
  const root = useRef<HTMLDivElement | null>(null);
  const origin = useRef<number | null>(null);
  const target = useRef<number | null>(null);

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let frame = 0;
    let visible = false;
    const loop = (now: number) => {
      if (origin.current === null) origin.current = now;
      if (target.current !== null) {
        origin.current = now - (target.current - START) * SLOW * 1000;
        target.current = null;
      }
      const tick = Math.floor(((now - origin.current) / 1000) * FPS);
      const t = START + ((tick / FPS / SLOW) % (END - START));
      setTime({ t: reduced ? 10.4 : t, tick });
      if (!reduced && visible) frame = requestAnimationFrame(loop);
    };
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      cancelAnimationFrame(frame);
      if (visible) frame = requestAnimationFrame(loop);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, []);

  const seek = (to: number) => {
    target.current = to;
  };

  const current = Math.max(0, STEPS.findIndex((step) => time.t >= step.from && time.t < step.to));

  return (
    <div ref={root}>
      <Scene t={time.t} tick={time.tick} />
      <div className="mt-5 flex gap-[3px]">
        {STEPS.map((step, i) => {
          const fill = i < current ? 1 : i > current ? 0 : Math.min(1, Math.max(0, (time.t - step.from) / (step.to - step.from)));
          return (
            <button
              key={step.label}
              type="button"
              onClick={() => seek(step.from)}
              // fixme: placeholder copy
              aria-label={`Step ${i + 1}: ${step.label}`}
              title={step.label}
              className="group flex-1 py-2"
            >
              <span className="relative block h-[3px] overflow-hidden bg-border transition-colors group-hover:bg-faint">
                <span className="absolute inset-y-0 left-0 bg-text2" style={{ width: `${fill * 100}%` }} />
              </span>
            </button>
          );
        })}
      </div>
      <p className="font-mono text-[11.5px] text-muted" aria-live="polite">
        {STEPS[current].label}
      </p>
    </div>
  );
}
