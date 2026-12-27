// The first page: how much is free, what to remove to get space back (best first), and what grew.
// Getting back means removing what piled up. Things you chose to have (apps, installers) are listed
// apart and never count as space you can get back.
import React, { useMemo, useState } from 'react';
import { ArrowRight, Clock, FolderClock, GitBranch, LayoutGrid, Layers, MemoryStick, Sparkles, Trash2, type LucideIcon } from 'lucide-react';
import { useStore, sel, isGone, trashBytes, type SelItem } from '../store';
import { api } from '../lib/api';
import { bytes, count, date, daysSince, splitBytes } from '../lib/format';
import { tint } from '../lib/categories';
import { Glyph } from '../lib/icons';
import { Tip } from '../components/ui/Tip';
import { Group, GroupEmpty } from '../components/ui/Group';
import { Stream } from './Stream';
import type { Grew } from '../lib/types';

/** An app not opened for this long is probably not needed. */
const IDLE_DAYS = 90;
/** Smaller steps aren't worth a row. */
const MIN_STEP = 200e6;

interface Step {
  id: string;
  icon: LucideIcon;
  color: string;
  title: string;
  sub: string;
  bytes: number;
  /** Not something that piled up: only for even more room. */
  extra?: boolean;
  action?: { label: string; primary?: boolean; run: () => void };
}

export const Overview: React.FC = () => {
  const volume = useStore((s) => s.volume);
  const steps = useSteps();
  const back = steps.filter((s) => !s.extra);
  const extra = steps.filter((s) => s.extra);
  const total = back.reduce((a, s) => a + s.bytes, 0);
  if (!volume) return <div className="p-6"><div className="h-[120px] rounded-[10px] shimmer" /></div>;
  let free = volume.free;
  return (
    <div className="scroll h-full">
      <div className="max-w-[820px] mx-auto px-6 pt-6 pb-10 flex flex-col gap-6">
        <Hero free={volume.free} total={volume.total} back={total} steps={back} />
        <Week />
        <Group title="Get space back">
          {back.length === 0 && <GroupEmpty>Nothing piled up. Factory fresh.</GroupEmpty>}
          {back.map((s) => {
            free += s.bytes;
            return <StepRow key={s.id} s={s} after={free} />;
          })}
        </Group>
        <WhatGrew />
        {extra.length > 0 && (
          <Group title="Even more room, if you want it">
            {extra.map((s) => {
              free += s.bytes;
              return <StepRow key={s.id} s={s} after={free} />;
            })}
          </Group>
        )}
      </div>
    </div>
  );
};

/** Everything that would give space back, the easiest first: no thinking needed, then your call. */
function useSteps(): Step[] {
  const findings = useStore((s) => s.findings);
  const apps = useStore((s) => s.apps);
  const volume = useStore((s) => s.volume);
  const gone = useStore((s) => s.gone);
  return useMemo(() => {
    const st = useStore.getState();
    const ready = Object.values(findings).filter((f) => !f.busy && f.action.type !== 'inspect' && f.category !== 'trash');
    const sum = (l: { bytes: number }[]) => l.reduce((a, f) => a + f.bytes, 0);
    const safe = ready.filter((f) => f.safety === 'safe');
    const trees = ready.filter((f) => f.rule === 'agents.worktree');
    const review = ready.filter((f) => f.safety === 'review' && f.rule !== 'agents.worktree');
    const temp = review.filter((f) => f.category === 'temp');
    const rest = review.filter((f) => f.category !== 'temp');
    const idle = (apps ?? []).filter((a) => !a.apple && !a.running && daysSince(a.last_used) > IDLE_DAYS && a.last_used && !isGone(gone, a.path));
    const swap = volume?.hidden.find((h) => h.kind === 'vm')?.bytes ?? 0;
    const trash = trashBytes(findings);
    const all: Step[] = [
      { id: 'safe', icon: Layers, color: '#5c9fa6', title: 'Builds and caches', sub: 'Your tools make them again', bytes: sum(safe), action: { label: 'Clean', primary: true, run: () => st.remove(safe.map(sel.finding)) } },
      { id: 'worktrees', icon: GitBranch, color: '#9187c8', title: `${count(trees.length)} finished worktree${trees.length === 1 ? '' : 's'}`, sub: 'Merged, nothing unsaved. Branches stay', bytes: sum(trees), action: { label: 'Show', run: () => st.go('worktrees') } },
      { id: 'trash', icon: Trash2, color: '#8a909c', title: 'Trash', sub: 'Uses space until you empty it', bytes: trash, action: { label: 'Empty…', run: () => st.pickTrash() } },
      { id: 'temp', icon: FolderClock, color: '#7f9ab0', title: 'Old temporary files', sub: 'Left in /tmp by agents and builds', bytes: sum(temp), action: { label: 'Select', run: () => { st.go('clutter'); st.setMany(temp.map(sel.finding), true); } } },
      { id: 'apps', extra: true, icon: LayoutGrid, color: '#c07990', title: `${count(idle.length)} app${idle.length === 1 ? '' : 's'} you don’t use`, sub: `${idle.slice().sort((a, b) => b.app_bytes + b.data_bytes - a.app_bytes - a.data_bytes).slice(0, 3).map((a) => a.name).join(', ')} · not opened in 3 months`, bytes: idle.reduce((a, x) => a + x.app_bytes + x.data_bytes, 0), action: { label: 'Show', run: () => st.go('apps') } },
      { id: 'rest', extra: true, icon: Sparkles, color: '#9aa66a', title: 'Other clutter', sub: 'Installers, leftovers, models: your call', bytes: sum(rest), action: { label: 'Show', run: () => st.go('clutter') } },
      { id: 'swap', icon: MemoryStick, color: '#5a84b8', title: 'Memory moved to disk', sub: 'Comes back when you restart your Mac', bytes: swap > 2e9 ? swap - 1.1e9 : 0 },
    ];
    return all.filter((s) => s.bytes >= MIN_STEP);
  }, [findings, apps, volume, gone]);
}

const Hero: React.FC<{ free: number; total: number; back: number; steps: Step[] }> = ({ free, total, back, steps }) => {
  const history = useStore((s) => s.changes?.free);
  const { value, unit } = splitBytes(free);
  const low = free / total < 0.08;
  const points = history ?? [];
  const top = points.reduce<[number, number] | null>((a, p) => (!a || p[1] > a[1] ? p : a), null);
  const dropped = top && top[1] - free > 10e9 && points.length > 2 ? top : null;
  return (
    <section>
      <div className="flex items-end gap-6">
        <div className="shrink-0">
          <div className="hero-num text-[44px] leading-[48px]" style={{ color: low ? 'var(--warn)' : undefined }}>
            {value}<span className="unit text-[20px] ml-1.5">{unit} free</span>
          </div>
          <div className="muted text-[12px] mt-1 num">
            {dropped ? `${bytes(dropped[1])} on ${date(dropped[0])}` : `of ${bytes(total)}`}
            {back > 0 && <> · <span style={{ color: 'var(--ok)' }}>{bytes(back)} you can get back</span></>}
          </div>
        </div>
      </div>
      <div className="flex h-[8px] rounded-[4px] overflow-hidden gap-[2px] mt-4" role="img" aria-label={`${bytes(back)} of ${bytes(total)} can be removed`}>
        <span style={{ flex: Math.max(0, total - free - back), background: 'var(--used)' }} />
        {steps.map((s) => (
          <Tip key={s.id} content={<span className="num">{s.title} · {bytes(s.bytes)}</span>} className="block" style={{ flex: s.bytes }}>
            <span className="block h-[8px]" style={{ background: s.color }} />
          </Tip>
        ))}
        <span style={{ flex: free, background: 'var(--track)' }} />
      </div>
    </section>
  );
};

/** The last week as a stream; the Timeline has the rest. */
const Week: React.FC = () => {
  const data = useStore((s) => s.timeline);
  const go = useStore((s) => s.go);
  const now = useMemo(() => Date.now() / 1000, [data]);
  const span = useMemo(() => ({ from: now - 7 * 86400, to: now }), [now]);
  if (!data) return <div className="h-[214px] rounded-[10px] shimmer" />;
  if (!data.added.length) return null;
  return (
    <section>
      <div className="flex items-center px-2.5 pb-1"><h2 className="text-[11px] font-semibold dim flex-1">What arrived in 7 days</h2><button className="text-[11px]" style={{ color: 'var(--accent-text)' }} onClick={() => go('timeline')}>Open Timeline</button></div>
      <Stream data={data} span={span} height={150} onClick={() => go('timeline')} />
    </section>
  );
};

const StepRow: React.FC<{ s: Step; after: number }> = ({ s, after }) => (
  <div className="flex items-center gap-3 px-3 h-[46px]">
    <span className="w-[24px] h-[24px] rounded-[6px] flex items-center justify-center shrink-0" style={{ background: tint(s.color, 18), color: s.color }}>
      <s.icon size={14} strokeWidth={1.9} />
    </span>
    <div className="flex-1 min-w-0">
      <div className="truncate">{s.title}</div>
      <div className="muted text-[11px] leading-[14px] truncate">{s.sub}</div>
    </div>
    <span className="num font-semibold w-[72px] text-right">{bytes(s.bytes)}</span>
    <Tip content="Free space after this and everything above it">
      <span className="num dim text-[12px] w-[78px] flex items-center justify-end gap-1"><ArrowRight size={11} />{bytes(after)}</span>
    </Tip>
    <span className="w-[72px] flex justify-end">
      {s.action && <button className={`btn btn-sm ${s.action.primary ? 'btn-primary' : ''}`} onClick={s.action.run}>{s.action.label}</button>}
    </span>
  </div>
);

const LABEL: Record<number, string> = { 1: '24 hours', 3: '3 days', 7: '7 days' };

const WhatGrew: React.FC = () => {
  const changes = useStore((s) => s.changes);
  const [picked, setPicked] = useState<number | null>(null);
  const periods = changes?.periods ?? [];
  const period = periods.find((p) => p.days === picked) ?? periods[periods.length - 1];
  const max = Math.max(1, ...(period?.rows.map((r) => r.grew) ?? []));
  return (
    <Group
      title={period ? `What grew since ${date(period.since)} · ${bytes(period.grew)}` : 'What grew'}
      extra={(
        <>
          {period?.estimated && <Tip content="From the files’ creation dates. Disko measures from now on."><Clock size={12} className="dim" /></Tip>}
          {periods.length > 1 && (
            <div className="seg">
              {periods.map((p) => <button key={p.days} className={p === period ? 'on seg-on' : ''} onClick={() => setPicked(p.days)}>{LABEL[p.days] ?? `${p.days} days`}</button>)}
            </div>
          )}
        </>
      )}
    >
      {!changes && Array.from({ length: 5 }, (_, i) => <div key={i} className="px-3 h-[36px] flex items-center"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.15 }} /></div>)}
      {changes && !period && <GroupEmpty>Disko looks at your whole disk first, then shows what’s new here.</GroupEmpty>}
      {period && period.rows.length === 0 && <GroupEmpty>Nothing grew much.</GroupEmpty>}
      {period?.rows.slice(0, 14).map((r) => <GrewRow key={r.path} r={r} max={max} />)}
    </Group>
  );
};

const GrewRow: React.FC<{ r: Grew; max: number }> = ({ r, max }) => {
  const home = useStore((s) => s.boot?.home ?? '');
  const findings = useStore((s) => s.findings);
  const openFolder = useStore((s) => s.openFolder);
  const items: SelItem[] = r.findings.map((id) => findings[id]).filter((f) => f && !f.busy).map(sel.finding);
  const can = items.reduce((a, i) => a + i.bytes, 0);
  const show = () => {
    const st = useStore.getState();
    st.clearSelection();
    st.go(r.icon === 'branch' ? 'worktrees' : 'clutter');
    st.setMany(items, true);
  };
  return (
    <div
      className="group flex items-center gap-3 px-3 h-[36px] row-hover"
      onClick={() => openFolder(r.path)}
      onMouseEnter={() => useStore.getState().setHover(r.path)}
      onMouseLeave={() => useStore.getState().setHover(null)}
      onContextMenu={(e) => { e.preventDefault(); api.reveal(r.path); }}
    >
      <Glyph name={r.icon} size={18} />
      <span className="truncate shrink-0 max-w-[45%]">{r.title}</span>
      <span className="dim truncate text-[11px] flex-1 min-w-0">{home && r.path.startsWith(home) ? `~${r.path.slice(home.length)}` : r.path}</span>
      {can >= 50e6 && (
        <Tip content="Select it for removal">
          <button className="text-[11px] num shrink-0" style={{ color: 'var(--accent-text)' }} onClick={(e) => { e.stopPropagation(); show(); }}>{bytes(can)} can go</button>
        </Tip>
      )}
      <span className="sizebar !w-[80px]"><i style={{ width: `${Math.max(3, (r.grew / max) * 100)}%`, background: 'var(--warn)' }} /></span>
      <span className="num w-[68px] text-right">+{bytes(r.grew)}</span>
    </div>
  );
};
