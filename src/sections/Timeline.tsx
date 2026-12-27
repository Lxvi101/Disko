// The timeline: a stream of everything that arrived and is still there. Pick a moment (click a bar,
// drag over a stretch, or a kind on the right) and the list shows exactly what came in, each with a
// way out. Removing something makes the stream narrower.
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Lock, Waves, X } from 'lucide-react';
import { useStore, sel, isGone, type SelItem } from '../store';
import { api } from '../lib/api';
import { bytes } from '../lib/format';
import { Checkbox } from '../components/ui/Checkbox';
import { Tip } from '../components/ui/Tip';
import { itemProps } from '../lib/interact';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import { kindColor, moment, Stream } from './Stream';
import type { Span } from '../lib/stream';
import type { Arrived, Finding, Timeline as Data } from '../lib/types';

const RANGES = [
  { days: 1, label: '24 hours' },
  { days: 3, label: '3 days' },
  { days: 7, label: '7 days' },
  { days: 30, label: '30 days' },
];

/** What removing a row means: the finding that knows how, the Trash, or why it stays. */
const pick = (r: Arrived, findings: Record<string, Finding>): SelItem => {
  const f = r.finding ? findings[r.finding] : undefined;
  if (f) return sel.finding(f);
  return { key: `p:${r.path}`, kind: 'path', paths: [r.path], bytes: r.bytes, title: r.title, safety: 'review', trash: true, locked: r.note ?? (r.finding ? 'On your keep list' : undefined) };
};

/** The data without rows that were just removed, until the app's own numbers arrive. */
function without(data: Data, removed: Arrived[]): Data {
  if (!removed.length) return data;
  const added = data.added.map((a) => [...a] as [number, number, number]);
  for (const r of removed) {
    let left = r.added;
    const near = added.filter((a) => a[0] === r.kind).sort((a, b) => Math.abs(a[1] - r.at) - Math.abs(b[1] - r.at));
    for (const a of near) {
      const take = Math.min(a[2], left);
      a[2] -= take;
      left -= take;
      if (left <= 0) break;
    }
  }
  return { ...data, added };
}

export const Timeline: React.FC = () => {
  const raw = useStore((s) => s.timeline);
  const gone = useStore((s) => s.gone);
  const findings = useStore((s) => s.findings);
  const [days, setDays] = useState(7);
  const [picked, setPicked] = useState<Span | null>(null);
  const [kind, setKind] = useState<number | null>(null);
  const [rows, setRows] = useState<Arrived[] | null>(null);
  const [loading, setLoading] = useState(false);

  // The right edge is the moment the data is from; it only moves when new data arrives.
  const now = useMemo(() => Date.now() / 1000, [raw]);
  const span = useMemo<Span>(() => ({ from: now - days * 86400, to: now }), [now, days]);
  const range = picked ?? span;
  const asked = useRef(0);
  useEffect(() => {
    const id = ++asked.current;
    setLoading(true);
    const t = window.setTimeout(() => {
      api.added(Math.floor(range.from), Math.ceil(range.to)).then((r) => { if (asked.current === id) setRows(r); }).catch(() => {}).finally(() => { if (asked.current === id) setLoading(false); });
    }, rows ? 120 : 0);
    return () => clearTimeout(t);
  }, [range.from, range.to, raw]);

  const removed = useMemo(() => (rows ?? []).filter((r) => isGone(gone, r.path)), [rows, gone]);
  const data = useMemo(() => (raw ? without(raw, removed) : null), [raw, removed]);
  const list = useMemo(() => (rows ?? []).filter((r) => (kind === null || r.kind === kind) && !isGone(gone, r.path)), [rows, kind, gone]);
  const total = useMemo(() => {
    if (!data) return 0;
    return data.added.reduce((a, [k, at, b]) => a + ((kind === null || k === kind) && at + 3600 > range.from && at < range.to ? b : 0), 0);
  }, [data, kind, range]);
  const removable = useMemo(() => {
    const m = new Map<string, SelItem>();
    // Only what Disko knows is clutter. Your own files can go too, but one by one.
    for (const r of list) { const i = pick(r, findings); if (i.kind === 'finding' && !i.locked && !i.busy) m.set(i.key, i); }
    return [...m.values()];
  }, [list, findings]);
  const max = Math.max(1, ...list.map((r) => r.added));

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>{data ? `${bytes(total)} arrived and still there` : 'Looking…'}</ToolbarSub>
      <ToolbarItems>
        <div className="seg">
          {RANGES.map((r) => <button key={r.days} className={days === r.days ? 'on seg-on' : ''} onClick={() => { setDays(r.days); setPicked(null); }}>{r.label}</button>)}
        </div>
      </ToolbarItems>
      <div className="px-6 pt-4 pb-3 shrink-0">
        {data ? <Stream data={data} span={span} height={250} picked={picked} onPick={setPicked} kind={kind} onKind={setKind} bars /> : <div className="h-[332px] rounded-[10px] shimmer" />}
      </div>
      <Picked range={picked} kind={kind} title={kind === null ? null : raw?.kinds[kind].title ?? null} total={total} onClear={() => { setPicked(null); setKind(null); }} items={removable} />
      <div className="scroll flex-1 min-h-0 pb-6 zebra" style={{ opacity: loading && rows ? 0.6 : 1, transition: 'opacity 160ms ease' }}>
        {!rows && Array.from({ length: 6 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.14 }} /></div>)}
        {list.map((r) => <Row key={r.path + r.whole} r={r} max={max} />)}
        {rows && list.length === 0 && (
          <div className="flex flex-col items-center justify-center gap-2 pt-10 muted"><Waves size={22} strokeWidth={1.5} />{raw?.added.length ? 'Nothing big arrived here.' : 'Disko looks at your whole disk first.'}</div>
        )}
      </div>
    </div>
  );
};

/** What the list shows, and taking all of it that can go. */
const Picked: React.FC<{ range: Span | null; kind: number | null; title: string | null; total: number; items: SelItem[]; onClear: () => void }> = ({ range, kind, title, total, items, onClear }) => {
  const setMany = useStore((s) => s.setMany);
  const selection = useStore((s) => s.selection);
  const n = items.filter((i) => selection.has(i.key)).length;
  return (
    <div className="th !h-[32px]">
      <Checkbox checked={n > 0 && n === items.length} mixed={n > 0 && n < items.length} disabled={!items.length} onChange={(v) => setMany(items, v)} />
      <span className="flex-1 min-w-0 flex items-center gap-2 text-[12px]" style={{ color: 'var(--text)' }}>
        {kind !== null && <span className="w-[8px] h-[8px] rounded-[2px]" style={{ background: kindColor(kind) }} />}
        <span className="truncate font-semibold">
          {title ? `${title} · ` : ''}{range ? `${moment(range.from)} – ${sameDay(range) ? new Date(range.to * 1000).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }) : moment(range.to)}` : 'Everything that arrived'}
        </span>
        {(range || kind !== null) && <Tip content="Show everything"><button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center row-hover" aria-label="Show everything" onClick={onClear}><X size={12} /></button></Tip>}
      </span>
      <span className="num">{items.length > 0 && `${bytes(items.reduce((a, i) => a + i.bytes, 0))} of it is clutter`}</span>
      <span className="num w-[140px] text-right text-[12px] font-semibold" style={{ color: 'var(--text)' }}>+{bytes(total)}</span>
      <span className="w-[20px]" />
    </div>
  );
};
const sameDay = (s: Span) => new Date(s.from * 1000).toDateString() === new Date(s.to * 1000 - 1).toDateString();

const Row: React.FC<{ r: Arrived; max: number }> = ({ r, max }) => {
  const findings = useStore((s) => s.findings);
  const home = useStore((s) => s.boot?.home ?? '');
  const toggle = useStore((s) => s.toggle);
  const remove = useStore((s) => s.remove);
  const item = pick(r, findings);
  const picked = useStore((s) => s.selection.has(item.key));
  const why = item.busy ?? item.locked;
  return (
    <div
      {...itemProps(item, { path: r.path, folder: r.path })}
      onMouseEnter={() => useStore.getState().setHover(r.path)}
      onMouseLeave={() => useStore.getState().setHover(null)}
      onClick={() => (why ? useStore.getState().openFolder(r.path) : toggle(item))}
      className={`tr group ${picked ? 'sel' : ''}`}
    >
      <Checkbox checked={picked} disabled={!!why} onChange={() => toggle(item)} title={why} />
      <span className="w-[8px] h-[8px] rounded-[2px] shrink-0" style={{ background: kindColor(r.kind) }} />
      <span className="flex-1 min-w-0 flex items-center gap-2">
        <span className="truncate shrink-0 max-w-[50%]">{r.title}</span>
        <span className="dim truncate text-[11px]">{home && r.path.startsWith(home) ? `~${r.path.slice(home.length)}` : r.path}</span>
      </span>
      {why && <Tip content={why}><Lock size={11} className="dim shrink-0" /></Tip>}
      <span className="w-[152px] text-[12px] muted truncate text-right">{moment(r.at)}</span>
      <span className="w-[140px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (r.added / max) * 100)}%`, background: kindColor(r.kind) }} /></span>
        <span className="w-[68px] text-right">+{bytes(r.added)}</span>
      </span>
      <span className="w-[20px] flex justify-end">
        {!why && (
          <Tip content={item.trash ? 'Move to Trash' : 'Remove'}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Remove" onClick={(e) => { e.stopPropagation(); remove([item]); }}><X size={12} /></button>
          </Tip>
        )}
      </span>
    </div>
  );
};
