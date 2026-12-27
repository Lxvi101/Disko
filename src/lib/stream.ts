// The maths behind the timeline's stream: what arrived per hour → smooth bands that only get wider.
import type { Timeline } from './types';

/** Sample points across the drawing. Fixed, so any two streams can morph into each other. */
export const COLS = 160;

export interface Span { from: number; to: number }

/** Running total per kind at each column: how much of what's still there had arrived by then. */
export function totals(t: Timeline, span: Span): Float64Array[] {
  const out = t.kinds.map(() => new Float64Array(COLS));
  const step = (span.to - span.from) / (COLS - 1);
  for (const [k, at, bytes] of t.added) {
    // Spread one hour's files over that hour; anything outside the span doesn't count.
    const a = Math.max(at, span.from);
    const b = Math.min(at + 3600, span.to);
    if (b <= a) continue;
    const first = Math.ceil((a - span.from) / step);
    for (let i = Math.max(0, first); i < COLS; i++) {
      const x = span.from + i * step;
      out[k][i] += bytes * Math.min(1, (x - a) / (b - a));
    }
  }
  return out.map(soften);
}

/** Round off the steps so it flows. A running total stays one, and the end stays exact. */
function soften(v: Float64Array): Float64Array {
  let cur = v;
  for (let pass = 0; pass < 2; pass++) {
    const n = new Float64Array(COLS);
    for (let i = 0; i < COLS; i++) n[i] = (cur[Math.max(0, i - 1)] + 2 * cur[i] + cur[Math.min(COLS - 1, i + 1)]) / 4;
    n[0] = cur[0];
    n[COLS - 1] = v[COLS - 1];
    cur = n;
  }
  return cur;
}

export interface Band { top: Float64Array; bottom: Float64Array }

/** Stack the bands around the middle, so the whole stream widens to both sides. */
export function layout(sums: Float64Array[], height: number, max: number): Band[] {
  const bands = sums.map(() => ({ top: new Float64Array(COLS), bottom: new Float64Array(COLS) }));
  const px = max > 0 ? height / max : 0;
  for (let i = 0; i < COLS; i++) {
    const all = sums.reduce((a, s) => a + s[i], 0) * px;
    let y = (height - all) / 2;
    for (let k = 0; k < sums.length; k++) {
      bands[k].top[i] = y;
      y += sums[k][i] * px;
      bands[k].bottom[i] = y;
    }
  }
  return bands;
}

/** A closed shape through both edges, with flat tangents where the edge turns (no overshoot). */
export function path(b: Band, width: number): string {
  const dx = width / (COLS - 1);
  const edge = (v: Float64Array, back: boolean) => {
    const m = new Float64Array(COLS);
    for (let i = 1; i < COLS - 1; i++) {
      const l = v[i] - v[i - 1];
      const r = v[i + 1] - v[i];
      m[i] = l * r <= 0 ? 0 : (2 * l * r) / (l + r);
    }
    m[COLS - 1] = v[COLS - 1] - v[COLS - 2];
    let d = '';
    const f = (n: number) => n.toFixed(2);
    if (!back) {
      for (let i = 1; i < COLS; i++) d += `C${f((i - 2 / 3) * dx)} ${f(v[i - 1] + m[i - 1] / 3)} ${f((i - 1 / 3) * dx)} ${f(v[i] - m[i] / 3)} ${f(i * dx)} ${f(v[i])}`;
    } else {
      for (let i = COLS - 1; i > 0; i--) d += `C${f((i - 1 / 3) * dx)} ${f(v[i] - m[i] / 3)} ${f((i - 2 / 3) * dx)} ${f(v[i - 1] + m[i - 1] / 3)} ${f((i - 1) * dx)} ${f(v[i - 1])}`;
    }
    return d;
  };
  return `M0 ${b.top[0].toFixed(2)}${edge(b.top, false)}L${width} ${b.bottom[COLS - 1].toFixed(2)}${edge(b.bottom, true)}Z`;
}

/** Labels at the right end, pushed apart so none overlap, in band order. */
export function spread(wanted: { k: number; y: number }[], gap: number, height: number): Map<number, number> {
  const l = wanted.slice().sort((a, b) => a.y - b.y).map((w) => ({ ...w }));
  for (let i = 1; i < l.length; i++) l[i].y = Math.max(l[i].y, l[i - 1].y + gap);
  const over = l.length ? l[l.length - 1].y - (height - gap / 2) : 0;
  if (over > 0) {
    l[l.length - 1].y -= over;
    for (let i = l.length - 2; i >= 0; i--) l[i].y = Math.min(l[i].y, l[i + 1].y - gap);
  }
  return new Map(l.map((x) => [x.k, x.y]));
}

/** Bytes that arrived per bar, for the bars under the stream. */
export function bars(t: Timeline, span: Span, n: number, only: number | null): number[] {
  const out = new Array<number>(n).fill(0);
  const w = (span.to - span.from) / n;
  for (const [k, at, b] of t.added) {
    if (only !== null && k !== only) continue;
    const i = Math.floor((at - span.from) / w);
    if (at + 3600 > span.from && i < n) out[Math.max(0, i)] += b;
  }
  return out;
}
