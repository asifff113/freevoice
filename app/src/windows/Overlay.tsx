// Overlay: a small pill above the taskbar with a live voice wave while dictating. No transcript text:
// the words go straight into the user's window. Only an error shows text.
//
// The wave is drawn on a canvas from `mic_level` events (one per 32 ms of audio). Levels can arrive in
// bursts (the worker is busy decoding for a moment), so they go into a small queue and the bars scroll
// at a steady pace from it.
import { useEffect, useRef, useState } from "react";
import { events, type DictationState } from "../api";

const BARS = 20;
const STEP_MS = 32; // one bar per mic_level
const WIDTH = 80; // canvas size in CSS px
const HEIGHT = 16;
const BAR_W = 2;
const MAX_QUEUE = 10;

/** dBFS → 0..1 bar height. About -58 dBFS (quiet room) is flat, -18 dBFS (loud speech) is full. */
function levelToHeight(rms: number): number {
  const x = Math.min(1, Math.max(0, (rms + 58) / 40));
  return Math.pow(x, 0.85);
}

type Kind = "idle" | "recording" | "finishing" | "error";

export function Overlay() {
  const [state, setState] = useState<DictationState>("idle");
  const canvas = useRef<HTMLCanvasElement>(null);
  const queue = useRef<number[]>([]);

  useEffect(() => {
    const subs = [
      events.onStateChanged((p) => {
        setState(p.state);
        if (p.state === "recording") queue.current = [];
      }),
      events.onMicLevel((p) => {
        const q = queue.current;
        q.push(levelToHeight(p.rms));
        if (q.length > MAX_QUEUE) q.splice(0, q.length - MAX_QUEUE);
      }),
    ];
    return () => {
      subs.forEach((s) => s.then((f) => f()));
    };
  }, []);

  const kind: Kind = typeof state === "object" ? "error" : state;
  const animate = kind === "recording" || kind === "finishing";

  useEffect(() => {
    if (!animate) return;
    const el = canvas.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    el.width = Math.round(WIDTH * dpr);
    el.height = Math.round(HEIGHT * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const grad = ctx.createLinearGradient(0, 0, WIDTH, 0);
    grad.addColorStop(0, "#4fb3ff");
    grad.addColorStop(0.5, "#6d7dff");
    grad.addColorStop(1, "#a66bff");

    const bars: number[] = new Array(BARS).fill(0);
    const gap = (WIDTH - BARS * BAR_W) / (BARS - 1);
    const mid = HEIGHT / 2;
    let smooth = 0;
    let acc = 0;
    let prev = performance.now();
    let raf = 0;

    const step = () => {
      const q = queue.current;
      let v: number;
      if (q.length > 0) {
        v = q.shift() ?? 0;
        // Behind after a burst: take two at once until the queue is short again.
        if (q.length > 4) v = Math.max(v, q.shift() ?? 0);
      } else {
        v = smooth * 0.8; // no level yet: let the last bar fade instead of freezing
      }
      smooth = smooth * 0.35 + v * 0.65;
      bars.shift();
      bars.push(smooth);
    };

    const draw = (t: number) => {
      ctx.clearRect(0, 0, WIDTH, HEIGHT);
      ctx.fillStyle = grad;
      ctx.beginPath();
      for (let i = 0; i < BARS; i++) {
        // Taper toward the ends, like a classic waveform icon.
        const env = 0.4 + 0.6 * Math.sin((Math.PI * (i + 0.5)) / BARS);
        let v = bars[i];
        if (kind === "finishing") v = 0.1 + 0.18 * (0.5 + 0.5 * Math.sin(t / 110 - i * 0.5));
        const h = Math.max(BAR_W, v * env * HEIGHT);
        ctx.roundRect(i * (BAR_W + gap), mid - h / 2, BAR_W, h, BAR_W / 2);
      }
      ctx.fill();
    };

    const frame = (t: number) => {
      acc = Math.min(acc + (t - prev), STEP_MS * 6);
      prev = t;
      while (acc >= STEP_MS) {
        acc -= STEP_MS;
        step();
      }
      draw(t);
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  }, [animate, kind]);

  return (
    <div className="overlay-wrap">
      <div className={`pill ${kind}`}>
        {typeof state === "object" ? (
          <span className="pill-error">{state.error}</span>
        ) : (
          <canvas ref={canvas} style={{ width: WIDTH, height: HEIGHT }} />
        )}
      </div>
    </div>
  );
}
