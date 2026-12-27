// The stream: everything that arrived and is still on the disk, widening from left to right, one
// colour per kind. Point at a moment to read it, click or drag to pick a span of time.
import React, { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { bytes } from '../lib/format';
import { bars, COLS, layout, path, spread, totals, type Span } from '../lib/stream';
import type { Timeline } from '../lib/types';

/** Colours by kind, checked for colour blindness in this order (dataviz reference palette). */
export const kindColor = (k: number) => `var(--stream-${k})`;

/** Room for the labels on the right (one-line labels need more). */
const WIDE = 164;
const BAR_H = 34;
/** Room above for the moment pointed at, below for the days. */
const HEAD = 20;
const FOOT = 18;

export interface StreamProps {
  data: Timeline;
  span: Span;
  height: number;
  /** Picked span of time, and one kind in focus. */
  picked?: Span | null;
  onPick?: (s: Span | null) => void;
  kind?: number | null;
  onKind?: (k: number | null) => void;
  onClick?: () => void;
  bars?: boolean;
}

const still = () => typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * Follows `target` like a critically damped spring, value by value, from wherever it is now and
 * with the speed it has. A change halfway through just bends the motion.
 */
function useFlow(target: Float64Array[], draw: (v: Float64Array[]) => void) {
  const cur = useRef<Float64Array[] | null>(null);
  const vel = useRef<Float64Array[]>([]);
  const goal = useRef(target);
  const raf = useRef(0);
  const paint = useRef(draw);
  paint.current = draw;
  goal.current = target;
  useLayoutEffect(() => {
    if (!cur.current || cur.current.length !== target.length) {
      // First time: grow out of a thin line.
      cur.current = still() ? target.map((t) => t.slice()) : target.map((t) => new Float64Array(t.length));
      vel.current = target.map((t) => new Float64Array(t.length));
    }
    if (still()) cur.current = target.map((t) => t.slice());
    let last = performance.now();
    const w = 11; // ≈ 0.45 s
    const tick = (now: number) => {
      const dt = Math.min(0.032, (now - last) / 1000);
      last = now;
      let moving = false;
      const c = cur.current!;
      const e = Math.exp(-w * dt);
      const top = Math.max(1e-9, ...goal.current.map((g) => g[g.length - 1]));
      for (let k = 0; k < c.length; k++) {
        const g = goal.current[k];
        for (let i = 0; i < g.length; i++) {
          const x = c[k][i] - g[i];
          const v = vel.current[k][i];
          const t = (v + w * x) * dt;
          c[k][i] = g[i] + (x + t) * e;
          vel.current[k][i] = (v - w * t) * e;
          if (Math.abs(x) > top * 2e-4) moving = true;
        }
      }
      if (!moving) cur.current = goal.current.map((t) => t.slice());
      paint.current(cur.current!);
      if (moving) raf.current = requestAnimationFrame(tick);
    };
    cancelAnimationFrame(raf.current);
    raf.current = requestAnimationFrame(tick);
    paint.current(cur.current);
    return () => cancelAnimationFrame(raf.current);
  }, [target]);
}

export const Stream: React.FC<StreamProps> = ({ data, span, height, picked, onPick, kind = null, onKind, onClick, bars: withBars }) => {
  const box = useRef<HTMLDivElement>(null);
  const paths = useRef<(SVGPathElement | null)[]>([]);
  const labels = useRef<(HTMLButtonElement | null)[]>([]);
  const [width, setWidth] = useState(0);
  const [at, setAt] = useState<{ x: number; band: number } | null>(null);
  const drag = useRef<number | null>(null);
  // Two lines per label when there's room, one when there isn't.
  const gap = Math.min(30, height / data.kinds.length);
  const oneLine = gap < 28;
  const GUTTER = oneLine ? 196 : WIDE;
  const w = Math.max(0, width - GUTTER);

  useLayoutEffect(() => {
    const el = box.current!;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    setWidth(el.clientWidth);
    return () => ro.disconnect();
  }, []);

  const sums = useMemo(() => totals(data, span), [data, span]);
  // Heights as shares of the drawing, so the scale eases along when the total changes.
  const shares = useMemo(() => {
    const max = Math.max(1, sums.reduce((a, s) => a + s[COLS - 1], 0));
    return sums.map((s) => s.map((v) => v / max));
  }, [sums]);
  const current = useRef<Float64Array[]>(shares);
  const draw = (v: Float64Array[]) => {
    current.current = v;
    if (!w) return;
    const bands = layout(v, height, 1);
    // Kinds with next to nothing have no label. `visibility`, because React sets the opacity.
    const ends = v.map((s, k) => ({ k, share: s[COLS - 1], y: (bands[k].top[COLS - 1] + bands[k].bottom[COLS - 1]) / 2 }));
    const place = spread(ends.filter((e) => e.share > 0.004), gap, height);
    bands.forEach((b, k) => {
      paths.current[k]?.setAttribute('d', path(b, w));
      const l = labels.current[k];
      if (!l) return;
      const y = place.get(k);
      l.style.visibility = y === undefined ? 'hidden' : 'visible';
      if (y !== undefined) l.style.transform = `translateY(${(y - (oneLine ? 8 : 14)).toFixed(1)}px)`;
    });
  };
  useFlow(shares, draw);
  // A new size needs a new drawing even when nothing moves.
  useLayoutEffect(() => draw(current.current), [w, height]);

  const n = Math.max(24, Math.min(96, Math.floor(w / 9)));
  const added = useMemo(() => bars(data, span, n, kind), [data, span, n, kind]);
  const maxBar = Math.max(1, ...added);
  const time = (x: number) => span.from + (Math.max(0, Math.min(w, x)) / Math.max(1, w)) * (span.to - span.from);
  const px = (t: number) => ((t - span.from) / (span.to - span.from)) * w;
  const total = height + (withBars ? BAR_H + 10 : 0);
  const days = useMemo(() => ticks(span), [span]);

  const move = (e: React.PointerEvent) => {
    const r = box.current!.getBoundingClientRect();
    const x = e.clientX - r.left;
    if (x > w && drag.current === null) { setAt(null); return; }
    const i = Math.max(0, Math.min(COLS - 1, Math.round((x / w) * (COLS - 1))));
    const y = e.clientY - r.top - HEAD;
    const bands = layout(current.current, height, 1);
    setAt({ x: Math.max(0, Math.min(w, x)), band: bands.findIndex((b) => y >= b.top[i] && y < b.bottom[i] && b.bottom[i] - b.top[i] > 1) });
    if (drag.current !== null && onPick && Math.abs(x - drag.current) > 4) {
      const [a, b] = [time(Math.min(drag.current, x)), time(Math.max(drag.current, x))];
      onPick({ from: a, to: b });
    }
  };
  const down = (e: React.PointerEvent) => {
    if (!onPick || e.button !== 0) return;
    const x = e.clientX - box.current!.getBoundingClientRect().left;
    if (x > w) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = x;
  };
  const up = (e: React.PointerEvent) => {
    const from = drag.current;
    drag.current = null;
    if (onClick) { onClick(); return; }
    if (from === null || !onPick) return;
    const x = e.clientX - box.current!.getBoundingClientRect().left;
    if (Math.abs(x - from) > 4) return;
    // A click picks that bar's span; clicking it again lets go.
    const i = Math.min(n - 1, Math.floor((x / w) * n));
    const s = (span.to - span.from) / n;
    const next = { from: span.from + i * s, to: span.from + (i + 1) * s };
    onPick(picked && Math.abs(picked.from - next.from) < 1 && Math.abs(picked.to - next.to) < 1 ? null : next);
  };

  const col = at ? Math.round((at.x / Math.max(1, w)) * (COLS - 1)) : 0;
  const focus = kind ?? (at && at.band >= 0 ? at.band : null);
  const sel = picked ? { x: Math.max(0, px(picked.from)), w: Math.max(3, Math.min(w, px(picked.to)) - Math.max(0, px(picked.from))) } : null;

  return (
    <div
      ref={box}
      className="stream relative select-none"
      style={{ height: HEAD + total + FOOT }}
      onPointerMove={move}
      onPointerLeave={() => drag.current === null && setAt(null)}
      onPointerDown={down}
      onPointerUp={up}
      role="img"
      aria-label="What arrived on your disk over time, by kind. The list below has the same as text."
    >
      <svg width={w} height={total} className="absolute left-0 overflow-visible" style={{ top: HEAD }}>
        {days.map((d) => <line key={d.at} x1={px(d.at)} x2={px(d.at)} y1={0} y2={total} stroke="var(--line)" strokeWidth={1} />)}
        {sel && <rect x={sel.x} y={-6} width={sel.w} height={total + 6} rx={5} fill="var(--accent-soft)" />}
        {data.kinds.map((kd, k) => (
          <path
            key={kd.id}
            ref={(el) => { paths.current[k] = el; }}
            fill={kindColor(k)}
            stroke="var(--bg-2)"
            strokeWidth={1.5}
            strokeLinejoin="round"
            style={{ opacity: focus === null || focus === k ? 1 : 0.28, transition: 'opacity 160ms ease' }}
          />
        ))}
        {withBars && (
          <g transform={`translate(0 ${height + 10})`}>
            {added.map((b, i) => {
              const h = b > 0 ? Math.max(2, (b / maxBar) * BAR_H) : 1;
              const on = !picked || (span.from + ((i + 0.5) * (span.to - span.from)) / n >= picked.from && span.from + ((i + 0.5) * (span.to - span.from)) / n < picked.to);
              return <rect key={i} x={(i * w) / n + 1} y={BAR_H - h} width={Math.max(1, w / n - 2)} height={h} rx={1.5} fill={b > 0 ? (kind === null ? 'var(--accent-text)' : kindColor(kind)) : 'var(--track)'} opacity={on ? 1 : 0.35} />;
            })}
          </g>
        )}
        {at && <line x1={at.x} x2={at.x} y1={0} y2={total} stroke="var(--text)" strokeOpacity={0.5} strokeWidth={1} />}
      </svg>
      <div className="absolute" style={{ top: HEAD, left: w + 12, width: GUTTER - 12, height }}>
        {data.kinds.map((kd, k) => (
          <button
            key={kd.id}
            ref={(el) => { labels.current[k] = el; }}
            className="absolute left-0 top-0 w-full text-left leading-[14px] flex items-start gap-1.5"
            style={{ opacity: focus === null || focus === k ? 1 : 0.4, transition: 'opacity 160ms ease' }}
            onPointerDown={(e) => e.stopPropagation()}
            onPointerUp={(e) => { if (!onClick) e.stopPropagation(); }}
            onClick={() => onKind?.(kind === k ? null : k)}
          >
            <span className="w-[8px] h-[8px] rounded-[2px] mt-[3px] shrink-0" style={{ background: kindColor(k) }} />
            {/* The size at the moment pointed at, or now. */}
            <span className={oneLine ? 'min-w-0 flex-1 flex items-baseline gap-2' : 'min-w-0'}>
              <span className={`truncate ${oneLine ? 'flex-1 text-[11px]' : 'block text-[12px]'}`}>{kd.title}</span>
              <span className={`num muted text-[11px] ${oneLine ? 'shrink-0' : 'block'}`}>{bytes(sums[k][at ? col : COLS - 1])}</span>
            </span>
          </button>
        ))}
      </div>
      {/* The moment pointed at, and how much had arrived by then. */}
      {at && w > 0 && (
        <div className="absolute top-0 pointer-events-none whitespace-nowrap text-[11px] leading-[16px] num" style={{ left: at.x, transform: `translateX(${(-100 * at.x) / w}%)` }}>
          <b className="font-semibold">+{bytes(sums.reduce((x, v) => x + v[col], 0))}</b> <span className="muted">by {moment(time(at.x))}</span>
        </div>
      )}
      <div className="absolute left-0 dim text-[11px] num" style={{ top: HEAD + total + 4, width: w }}>
        {days.filter((d) => px(d.at) < w - 78).map((d) => <span key={d.at} className="absolute whitespace-nowrap" style={{ left: px(d.at) + 3 }}>{d.label}</span>)}
        <span className="absolute right-0">now</span>
      </div>
    </div>
  );
};

/** "Thu 24 Dec, 14:00" */
export function moment(t: number, withTime = true): string {
  const d = new Date(t * 1000);
  const day = d.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
  return withTime ? `${day}, ${d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}` : day;
}

/** Where days (or hours) begin, about seven of them. */
function ticks(span: Span): { at: number; label: string }[] {
  const hours = (span.to - span.from) / 3600;
  const step = hours <= 30 ? 4 : hours <= 80 ? 12 : hours <= 200 ? 24 : 24 * 5;
  const d = new Date(span.from * 1000);
  d.setHours(0, 0, 0, 0);
  const out: { at: number; label: string }[] = [];
  while (d.getTime() / 1000 < span.to) {
    const at = d.getTime() / 1000;
    if (at >= span.from) {
      const midnight = d.getHours() === 0;
      out.push({ at, label: midnight ? d.toLocaleDateString(undefined, { weekday: hours > 200 ? undefined : 'short', day: 'numeric', month: hours > 200 ? 'short' : undefined }) : d.toLocaleTimeString(undefined, { hour: 'numeric' }) });
    }
    if (step >= 24) d.setDate(d.getDate() + step / 24); else d.setHours(d.getHours() + step);
  }
  return out;
}
