"use client";

import { useEffect, useRef, useState } from "react";

function fmt(s: number) {
  if (!Number.isFinite(s)) return "0:00";
  const m = Math.floor(s / 60);
  const r = Math.floor(s % 60);
  return `${m}:${r.toString().padStart(2, "0")}`;
}

export interface Capture {
  src: string;
  poster: string;
  durationHint?: number;
}

export default function VideoPlayer({ dark, light, ratio }: { dark: Capture; light: Capture; ratio: string }) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const fillRef = useRef<HTMLDivElement | null>(null);
  const [isLight, setIsLight] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [scrubbing, setScrubbing] = useState(false);
  const scrubbingRef = useRef(false);
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    if (!expanded) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setExpanded(false);
    };
    document.addEventListener("keydown", onKey);
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
    };
  }, [expanded]);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    const tick = () => {
      const v = videoRef.current;
      const fill = fillRef.current;
      if (v && fill && v.duration && !scrubbingRef.current) {
        fill.style.width = `${(v.currentTime / v.duration) * 100}%`;
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  const capture = isLight ? light : dark;

  useEffect(() => {
    const query = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => setIsLight(query.matches);
    apply();
    query.addEventListener("change", apply);
    return () => query.removeEventListener("change", apply);
  }, []);

  const [track, setTrack] = useState({ src: capture.src, duration: capture.durationHint ?? 0, time: 0 });
  const current = track.src === capture.src ? track : { src: capture.src, duration: capture.durationHint ?? 0, time: 0 };
  const { duration, time } = current;
  const setTime = (t: number) => setTrack({ ...current, time: t });

  function toggle() {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) v.play();
    else v.pause();
  }

  function seekTo(clientX: number, el: HTMLElement) {
    const v = videoRef.current;
    if (!v || !duration) return;
    const rect = el.getBoundingClientRect();
    const at = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    v.currentTime = at * duration;
    setTime(at * duration);
  }

  function onScrubDown(e: React.PointerEvent<HTMLDivElement>) {
    e.currentTarget.setPointerCapture(e.pointerId);
    scrubbingRef.current = true;
    setScrubbing(true);
    seekTo(e.clientX, e.currentTarget);
  }

  function onScrubMove(e: React.PointerEvent<HTMLDivElement>) {
    if (!scrubbingRef.current) return;
    seekTo(e.clientX, e.currentTarget);
  }

  function onScrubEnd() {
    if (!scrubbingRef.current) return;
    scrubbingRef.current = false;
    setScrubbing(false);
  }

  function onKeyDown(e: React.KeyboardEvent) {
    const v = videoRef.current;
    if (!v) return;
    if (e.key === " " || e.key === "k") {
      e.preventDefault();
      toggle();
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      v.currentTime = Math.max(0, v.currentTime - 2);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      v.currentTime = Math.min(duration, v.currentTime + 2);
    }
  }

  const progress = duration ? (time / duration) * 100 : 0;
  const [ratioW, ratioH] = ratio.split("/").map((part) => parseFloat(part));
  const modalWidth = `min(90vw, calc((90vh - 46px) * ${ratioW / ratioH}))`;

  return (
    <figure
      onKeyDown={onKeyDown}
      tabIndex={0}
      className={
        expanded
          ? "fixed inset-0 z-50 flex flex-col items-center justify-center bg-bg/90 backdrop-blur-sm focus:outline-none"
          : "focus:outline-none"
      }
    >
      {expanded && (
        <button
          type="button"
          onClick={() => setExpanded(false)}
          // fixme: placeholder copy
          aria-label="Close"
          className="absolute top-4 right-5 grid h-[32px] w-[32px] place-items-center text-muted transition-colors hover:text-text"
        >
          <svg width="14" height="14" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" aria-hidden>
            <path d="M1 1l10 10M11 1L1 11" />
          </svg>
        </button>
      )}
      <div
        className="relative w-full overflow-hidden rounded-[7px] border border-border"
        style={expanded ? { maxWidth: modalWidth } : undefined}
      >
        <video
          ref={videoRef}
          key={capture.src}
          src={capture.src}
          poster={capture.poster}
          preload="none"
          playsInline
          muted
          className="block w-full cursor-pointer"
          style={{ aspectRatio: ratio }}
          onClick={toggle}
          onPlay={() => setPlaying(true)}
          onPause={() => setPlaying(false)}
          onEnded={() => setPlaying(false)}
          onTimeUpdate={(e) => {
            if (!scrubbingRef.current) setTime(e.currentTarget.currentTime);
          }}
          onLoadedMetadata={(e) => setTrack({ ...current, duration: e.currentTarget.duration })}
        />

        {!playing && (
          <button
            type="button"
            onClick={toggle}
            // fixme: placeholder copy
            aria-label="Play demo"
            className="group absolute inset-0 grid place-items-center"
          >
            <span className="flex items-center gap-2.5 border border-border bg-bg/75 py-2 pr-4 pl-3.5 font-mono text-[11px] text-text backdrop-blur-sm transition-colors group-hover:bg-bg/90">
              <svg width="9" height="11" viewBox="0 0 9 11" aria-hidden>
                <path d="M0 0L9 5.5L0 11Z" fill="currentColor" />
              </svg>
              {/* fixme: placeholder copy */}
              play
            </span>
          </button>
        )}
      </div>

      <figcaption className="flex h-[38px] w-full items-center gap-3 pt-1" style={expanded ? { maxWidth: modalWidth } : undefined}>
        <button
          type="button"
          onClick={toggle}
          // fixme: placeholder copy
          aria-label={playing ? "Pause" : "Play"}
          className="grid h-[22px] w-[22px] place-items-center text-muted transition-colors hover:text-text"
        >
          {playing ? (
            <svg width="8" height="10" viewBox="0 0 8 10" aria-hidden>
              <rect width="2.5" height="10" fill="currentColor" />
              <rect x="5.5" width="2.5" height="10" fill="currentColor" />
            </svg>
          ) : (
            <svg width="8" height="10" viewBox="0 0 8 10" aria-hidden>
              <path d="M0 0L8 5L0 10Z" fill="currentColor" />
            </svg>
          )}
        </button>

        <div
          onPointerDown={onScrubDown}
          onPointerMove={onScrubMove}
          onPointerUp={onScrubEnd}
          onPointerCancel={onScrubEnd}
          onLostPointerCapture={onScrubEnd}
          className="group flex-1 cursor-pointer touch-none py-2"
          role="slider"
          // fixme: placeholder copy
          aria-label="Seek"
          aria-valuemin={0}
          aria-valuemax={Math.round(duration)}
          aria-valuenow={Math.round(time)}
          tabIndex={-1}
        >
          <div className="relative h-[2px] rounded-full bg-border">
            <div
              ref={fillRef}
              className="absolute inset-y-0 left-0 rounded-full bg-text2"
              style={playing && !scrubbing ? undefined : { width: `${progress}%` }}
            >
              <span
                aria-hidden
                className="absolute top-1/2 right-0 h-[10px] w-[10px] -translate-y-1/2 translate-x-1/2 rounded-full bg-text2 transition-transform group-hover:scale-110"
              />
            </div>
          </div>
        </div>

        <span className="font-mono text-[11px] tabular-nums text-faint">
          {fmt(time)} / {fmt(duration)}
        </span>

        <button
          type="button"
          onClick={() => setExpanded(!expanded)}
          // fixme: placeholder copy
          aria-label={expanded ? "Close" : "Expand"}
          className="grid h-[22px] w-[22px] place-items-center text-muted transition-colors hover:text-text"
        >
          {expanded ? (
            <svg width="11" height="11" viewBox="0 0 10 10" fill="none" stroke="currentColor" aria-hidden>
              <path d="M9 4H6V1M1 6h3v3" />
            </svg>
          ) : (
            <svg width="11" height="11" viewBox="0 0 10 10" fill="none" stroke="currentColor" aria-hidden>
              <path d="M6 1h3v3M4 9H1V6" />
            </svg>
          )}
        </button>
      </figcaption>
    </figure>
  );
}
