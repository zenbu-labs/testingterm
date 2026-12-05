"use client";

import { useEffect, useRef, useState } from "react";
import { type Face, Sprite, type Rows, robot } from "./sprites";

const FPS = 12;
const LOOP = 10.5;
const W = 160;
const GROUND = 70;
const STAND_Y = GROUND - 18;
const BOOK_X = 78;
const BOOK_TOP = 25;
const BOOK_H = 11;
const STOP_X = BOOK_X + 1 - 8;

const OPEN_BOOK: Rows = [
  "ooooooooooooooo",
  "olttttlolttttlo",
  "ollllllollllllo",
  "olttttlolttttlo",
  "ollllllollllllo",
  "ooooooooooooooo",
];
const OPEN_BOOK_FLIP: Rows = [
  "ooooooooooooooo",
  "olttttlollllllo",
  "ollllllolttttlo",
  "olttttlollllllo",
  "ollllllolttttlo",
  "ooooooooooooooo",
];

const JUMPS = [
  { at: 3.0, peak: 8 },
  { at: 3.9, peak: 12 },
  { at: 4.8, peak: 16 },
];
const AIR = 0.55;
const GRAB = JUMPS[2].at + AIR * 0.4;

const SHELF_YS = [22, 36, 50, 64];
const SHADES = ["w", "g", "t", "w", "g", "w", "t", "g", "w"];
const BAND: Record<string, string> = { w: "g", g: "t", t: "l", R: "l", G: "l", B: "l" };

type Book = { x: number; y: number; w: number; h: number; c: string };

function books(caseX: number, caseW: number, seed: number): Book[] {
  const out: Book[] = [];
  SHELF_YS.forEach((shelfY, s) => {
    let x = caseX + 2;
    let i = 0;
    while (x < caseX + caseW - 4) {
      const n = (seed * 31 + s * 17 + i * 7) % 97;
      const w = 2 + (n % 3);
      const h = 9 + (n % 4);
      let c = SHADES[(n + i) % SHADES.length];
      if (seed === 2 && s === 1 && i >= 3 && i <= 5) c = ["R", "G", "B"][i - 3];
      out.push({ x, y: shelfY - h, w, h, c });
      x += w + (n % 5 === 0 ? 1 : 0);
      i++;
    }
  });
  return out;
}

const CASE_A = { x: 54, w: 50 };
const CASE_B = { x: 106, w: 46 };
const BOOKS = [...books(CASE_A.x, CASE_A.w, 1), ...books(CASE_B.x, CASE_B.w, 2)].filter(
  (b) => !(b.y < BOOK_TOP + BOOK_H && b.y + b.h > BOOK_TOP && b.x < BOOK_X + 4 && b.x + b.w > BOOK_X - 1),
);

function line(x0: number, y0: number, x1: number, y1: number): [number, number][] {
  const steps = Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0), 1);
  return Array.from({ length: steps + 1 }, (_, i) => [
    Math.round(x0 + ((x1 - x0) * i) / steps),
    Math.round(y0 + ((y1 - y0) * i) / steps),
  ]);
}

function progress(t: number, a: number, b: number) {
  return Math.min(1, Math.max(0, (t - a) / (b - a)));
}

function Bookcase({ x, w }: { x: number; w: number }) {
  return (
    <g>
      <rect x={x - 2} y={6} width={w + 4} height={2} className="px-o" />
      <rect x={x} y={8} width={w} height={GROUND - 8} className="px-o" />
      <rect x={x + 1} y={9} width={w - 2} height={GROUND - 10} className="px-s" />
      {SHELF_YS.map((y) => (
        <rect key={y} x={x + 1} y={y} width={w - 2} height={2} className="px-o" />
      ))}
    </g>
  );
}

function Room({ grabbed, tick }: { grabbed: boolean; tick: number }) {
  return (
    <g>
      <rect x={0} y={GROUND} width={W} height={2} className="px-g" />
      <rect x={0} y={GROUND - 3} width={W} height={1} className="px-w" />

      <rect x={18} y={39} width={1} height={GROUND - 39} className="px-o" />
      <rect x={15} y={GROUND - 1} width={7} height={1} className="px-o" />
      {[6, 6, 8, 8, 10, 10, 12].map((w, i) => (
        <rect key={i} x={19 - w / 2} y={31 + i} width={w} height={1} className="px-y" />
      ))}
      <rect x={13} y={38} width={12} height={1} className="px-o" />

      <Bookcase {...CASE_A} />
      <Bookcase {...CASE_B} />
      {BOOKS.map((b, i) => (
        <g key={i}>
          <rect x={b.x} y={b.y} width={b.w} height={b.h} className={`px-${b.c}`} />
          <rect x={b.x} y={b.y + 2} width={b.w} height={1} className={`px-${BAND[b.c]}`} />
        </g>
      ))}
      {!grabbed && <rect x={BOOK_X} y={BOOK_TOP} width={3} height={BOOK_H} className="px-l" />}
      {!grabbed && tick % 8 < 3 && (
        <g className="px-l">
          <rect x={BOOK_X + 5} y={BOOK_TOP - 2} width={1} height={3} />
          <rect x={BOOK_X + 4} y={BOOK_TOP - 1} width={3} height={1} />
        </g>
      )}

      {[...line(138, 4, 152, GROUND - 1), ...line(144, 4, 158, GROUND - 1)].map(([x, y], i) => (
        <rect key={i} x={x} y={y} width={1} height={1} className="px-t" />
      ))}
      {[12, 22, 32, 42, 52, 62].map((y) => {
        const left = Math.round(138 + ((y - 4) * 14) / (GROUND - 5));
        return <rect key={y} x={left} y={y} width={6} height={1} className="px-t" />;
      })}
    </g>
  );
}

type Pose = "down" | "out" | "upout";

function armEnd(pose: Pose, side: "l" | "r", x: number, y: number): [number, number] {
  const ends: Record<Pose, [number, number]> = { down: [-1, 4], out: [-6, -2], upout: [-5, -7] };
  const [dx, dy] = ends[pose];
  return side === "l" ? [x + 3 + dx, y + 12 + dy] : [x + 12 - dx, y + 12 + dy];
}

function Frame({ t, tick }: { t: number; tick: number }) {
  const step = Math.floor(t * FPS);
  const walking = t < 2.4;
  const x = walking ? Math.round(-16 + (STOP_X + 16) * progress(t, 0, 2.4)) : STOP_X;

  let lift = 0;
  let squash = 0;
  let airborne = false;
  for (const j of JUMPS) {
    if (t >= j.at - 0.15 && t < j.at) squash = 1;
    if (t >= j.at && t < j.at + AIR) {
      const p = (t - j.at) / AIR;
      lift = Math.round(j.peak * 4 * p * (1 - p));
      airborne = true;
    }
    if (t >= j.at + AIR && t < j.at + AIR + 0.12) squash = 1;
  }

  const grabbed = t >= GRAB;
  const fallP = progress(t, GRAB, GRAB + 0.45);
  const bonk = t >= GRAB + 0.45 && t < GRAB + 0.95;
  const holding = t >= GRAB + 0.95;
  const reading = t >= 6.6;
  const flailing = airborne && !(t >= GRAB - 0.08 && t < GRAB + 0.2);
  const reaching = t >= GRAB - 0.08 && t < GRAB + 0.2;

  const y = STAND_Y - lift + squash;
  const face: Face = reading ? "reading" : t >= 3.9 && t < GRAB ? "strain" : t >= 2.4 && !holding ? "up" : "normal";
  const legLeft = walking ? (step % 4 < 2 ? 2 : 1) : airborne ? 1 : 2;
  const legRight = walking ? (step % 4 < 2 ? 1 : 2) : airborne ? 1 : 2;
  const bob = walking && step % 4 < 2 ? 1 : 0;

  const flip = step % 4 < 2;
  const leftPose: Pose = flailing ? (flip ? "upout" : "out") : "down";
  const rightPose: Pose = flailing ? (flip ? "out" : "upout") : "down";

  const bookY = Math.round(BOOK_TOP + (y + 2 - BOOK_H - BOOK_TOP) * fallP);

  return (
    <>
      <Room grabbed={grabbed} tick={tick} />

      <g transform={`translate(0 ${bob})`}>
        <rect x={x + 5} y={y + 16} width={1} height={legLeft} className="px-o" />
        <rect x={x + 10} y={y + 16} width={1} height={legRight} className="px-o" />
        <Sprite rows={robot(0, face)} x={x} y={y} />
        {holding ? (
          <>
            <Sprite rows={reading && tick % 24 < 3 ? OPEN_BOOK_FLIP : OPEN_BOOK} x={x} y={y + 11} />
            <rect x={x - 1} y={y + 13} width={2} height={1} className="px-l" />
            <rect x={x + 14} y={y + 13} width={2} height={1} className="px-l" />
          </>
        ) : reaching ? (
          <>
            {[...line(x + 3, y + 12, x + 1, y + 2), ...line(x + 1, y + 2, x + 6, y - 3), ...line(x + 12, y + 12, x + 14, y + 2), ...line(x + 14, y + 2, x + 9, y - 3)].map(([px, py], i) => (
              <rect key={i} x={px} y={py} width={1} height={1} className="px-o" />
            ))}
            <rect x={x + 6} y={y - 4} width={4} height={1} className="px-l" />
          </>
        ) : (
          (["l", "r"] as const).map((side) => {
            const [ex, ey] = armEnd(side === "l" ? leftPose : rightPose, side, x, y);
            const sx = side === "l" ? x + 3 : x + 12;
            return (
              <g key={side}>
                {line(sx, y + 12, ex, ey).map(([px, py], i) => (
                  <rect key={i} x={px} y={py} width={1} height={1} className="px-o" />
                ))}
                <rect x={ex} y={ey} width={1} height={1} className="px-l" />
              </g>
            );
          })
        )}
      </g>

      {t >= JUMPS[1].at + AIR && t < JUMPS[2].at && (
        <g className="px-l">
          <rect x={x + 15} y={y + 2} width={1} height={2} />
          <rect x={x + 16} y={y + 4} width={1} height={1} />
        </g>
      )}
      {t >= JUMPS[2].at && t < GRAB && (
        <g className="px-t">
          <rect x={x - 5} y={y + 6} width={2} height={1} />
          <rect x={x + 19} y={y + 6} width={2} height={1} />
          <rect x={x - 4} y={y + 10} width={2} height={1} />
          <rect x={x + 18} y={y + 10} width={2} height={1} />
        </g>
      )}
      {grabbed && fallP < 1 && <rect x={BOOK_X} y={bookY} width={3} height={BOOK_H} className="px-l" />}
      {bonk && (
        <g className="px-Y">
          <rect x={x + 2} y={y - 1 + (step % 2)} width={1} height={1} />
          <rect x={x + 8} y={y - 4} width={1} height={1} />
          <rect x={x + 14} y={y - 1 + ((step + 1) % 2)} width={1} height={1} />
        </g>
      )}
    </>
  );
}

export default function ReadingScene() {
  const [time, setTime] = useState({ t: 0, tick: 0 });
  const root = useRef<SVGSVGElement | null>(null);

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let frame = 0;
    let started = 0;
    const loop = (now: number) => {
      if (!started) started = now;
      const tick = Math.floor(((now - started) / 1000) * FPS);
      setTime({ t: reduced ? 8 : (tick / FPS) % LOOP, tick });
      if (!reduced) frame = requestAnimationFrame(loop);
    };
    const observer = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(frame);
      if (entry.isIntersecting) frame = requestAnimationFrame(loop);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, []);

  return (
    <svg
      ref={root}
      viewBox={`0 0 ${W} 72`}
      className="block w-full"
      shapeRendering="crispEdges"
      role="img"
      // fixme: placeholder copy
      aria-label="The agent walks into a library, jumps and flails twice for a book on a high shelf, grabs it on the third try, gets bonked, then reads it"
    >
      <Frame t={time.t} tick={time.tick} />
    </svg>
  );
}
