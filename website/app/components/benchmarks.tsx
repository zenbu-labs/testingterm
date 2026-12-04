"use client";

import { useEffect, useRef, useState } from "react";

export interface Benchmark {
  label: string;
  ms: number;
}

const SLOWDOWN = 50;

function format(ms: number) {
  return ms < 1 ? ms.toFixed(2) : Number.isInteger(ms) ? String(ms) : ms.toFixed(1);
}

export default function Benchmarks({ items }: { items: Benchmark[] }) {
  const max = Math.max(...items.map((b) => b.ms));
  const [elapsed, setElapsed] = useState(0);
  const root = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let frame = 0;
    let started = 0;
    const tick = (now: number) => {
      if (!started) started = now;
      const t = reduced ? max : Math.min(max, (now - started) / SLOWDOWN);
      setElapsed(t);
      if (t < max) frame = requestAnimationFrame(tick);
    };
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        observer.disconnect();
        frame = requestAnimationFrame(tick);
      },
      { threshold: 0.5 },
    );
    observer.observe(el);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [max]);

  return (
    <div ref={root}>
      <div className="font-mono text-[11.5px] text-faint">
        <span>
          <span className="text-[22px] tracking-[-0.02em] text-text tabular-nums">{format(elapsed)}</span> ms
        </span>
      </div>

      <div className="mt-4 grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-3 text-[12.5px] sm:grid-cols-[230px_minmax(0,1fr)_56px]">
        {items.map((b) => {
          const fill = Math.min(elapsed, b.ms) / max;
          const finished = elapsed >= b.ms;
          return (
            <div key={b.label} className="contents">
              <span className="leading-5 text-muted max-sm:col-span-2 max-sm:-mb-2">
                {b.label}
              </span>
              <div className="relative my-[6px] h-2 rounded-full bg-panel2">
                <div
                  className="absolute inset-y-0 left-0 rounded-full bg-ok"
                  style={{ width: `${Math.max(fill * 100, finished ? 0.6 : 0)}%` }}
                />
              </div>
              <span
                className={`text-right font-mono leading-5 text-text2 tabular-nums transition-opacity duration-200 ${
                  finished ? "opacity-100" : "opacity-0"
                }`}
              >
                {format(b.ms)}ms
              </span>
            </div>
          );
        })}
      </div>

    </div>
  );
}
