import React, { useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Check, ChevronRight, Clock, CloudDownload, History, Info, Lock, Repeat, Search, Terminal, Trash2, X } from 'lucide-react';
import { useStore, sel } from '../store';
import { api } from '../lib/api';
import { CATEGORIES, tint, type CategoryMeta } from '../lib/categories';
import { age, bytes, count } from '../lib/format';
import { Icon } from '../lib/icons';
import { Checkbox } from '../components/ui/Checkbox';
import { itemProps } from '../lib/interact';
import { Tip } from '../components/ui/Tip';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { Category, Finding, Routine } from '../lib/types';

type SortKey = 'size' | 'name' | 'used';

/** What removing it would give back: findings that only explain something (`inspect`) count as nothing. */
const cleanupBytes = (f: Finding) => (f.action.type === 'inspect' ? 0 : f.bytes);
interface Group { meta: CategoryMeta; items: Finding[]; bytes: number; held: number }

/** Everything Disko found, as one table grouped by kind. Select rows, then Remove in the status bar. */
export const Clutter: React.FC = () => {
  const findings = useStore((s) => s.findings);
  const scanning = useStore((s) => !!s.progress && s.progress.phase !== 'done' && s.progress.phase !== 'none');
  const remove = useStore((s) => s.remove);
  const hasSelection = useStore((s) => s.selection.size > 0);
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: 'size', desc: true });
  const [open, setOpen] = useState<Set<Category> | null>(null);

  const list = useMemo(() => Object.values(findings), [findings]);
  // Only what can go now counts; things in use or refused (`busy`) are listed but not added up,
  // and findings that only explain something (`inspect`) never count.
  const total = list.reduce((a, f) => a + (f.busy ? 0 : cleanupBytes(f)), 0);
  const heldBytes = list.reduce((a, f) => a + (f.busy ? cleanupBytes(f) : 0), 0);
  const safe = list.filter((f) => f.safety === 'safe' && !f.busy && f.category !== 'trash' && f.action.type !== 'inspect');
  const safeBytes = safe.reduce((a, f) => a + f.bytes, 0);

  const groups: Group[] = useMemo(() => {
    const q = query.trim().toLowerCase();
    const match = (f: Finding) => !q || f.title.toLowerCase().includes(q) || (f.detail ?? '').toLowerCase().includes(q) || f.paths.some((p) => p.toLowerCase().includes(q));
    const m = new Map<Category, Finding[]>();
    for (const f of list) if (match(f)) m.set(f.category, [...(m.get(f.category) ?? []), f]);
    const dir = sort.desc ? -1 : 1;
    const cmp = (a: Finding, b: Finding) =>
      (a.busy ? 1 : 0) - (b.busy ? 1 : 0) ||
      (sort.key === 'name' ? dir * a.title.localeCompare(b.title) : sort.key === 'used' ? dir * ((a.last_used ?? 0) - (b.last_used ?? 0)) : dir * (a.bytes - b.bytes));
    const sum = (items: Finding[], busy: boolean) => items.reduce((a, f) => a + (!!f.busy === busy ? cleanupBytes(f) : 0), 0);
    return CATEGORIES.filter((c) => m.has(c.id))
      .map((c) => {
        const items = m.get(c.id)!.sort(cmp);
        return { meta: c, items, bytes: sum(items, false), held: sum(items, true) };
      })
      .sort((a, b) => (a.meta.id === 'trash' ? 1 : b.meta.id === 'trash' ? -1 : sort.key === 'name' ? dir * a.meta.label.localeCompare(b.meta.label) : b.bytes - a.bytes || b.held - a.held));
  }, [list, query, sort]);

  // The biggest group starts open; after that the user decides.
  const isOpen = (id: Category) => (open ? open.has(id) : groups[0]?.meta.id === id) || !!query.trim();
  const toggleOpen = (id: Category) => {
    const next = new Set(open ?? (groups[0] ? [groups[0].meta.id] : []));
    if (next.has(id)) next.delete(id); else next.add(id);
    setOpen(next);
  };
  const max = Math.max(1, ...list.map((f) => f.bytes));
  const head = (key: SortKey, label: string, cls: string) => (
    <span className={cls}>
      <button className={sort.key === key ? 'on' : ''} onClick={() => setSort((s) => ({ key, desc: s.key === key ? !s.desc : key !== 'name' }))}>
        {label}{sort.key === key && <span className="text-[9px]">{sort.desc ? '▼' : '▲'}</span>}
      </button>
    </span>
  );

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>
        {bytes(total)} · {count(list.length)} items
        {heldBytes > 0 && <span className="ml-2">+ {bytes(heldBytes)} in use</span>}
        {scanning && <span className="ml-2 inline-flex items-center gap-1.5"><span className="w-1.5 h-1.5 rounded-full" style={{ background: 'var(--accent-text)', animation: 'breathe 1.6s ease-in-out infinite' }} />looking</span>}
      </ToolbarSub>
      <ToolbarItems>
        <label className="field w-[180px]">
          <Search />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search" spellCheck={false} />
          {query && <button aria-label="Clear" onClick={() => setQuery('')}><X size={12} className="dim" /></button>}
        </label>
        {safe.length > 0 && (
          <Tip content={`Everything marked safe, ${count(safe.length)} items. Your tools rebuild it.`} side="bottom">
            <button className={`btn ${hasSelection ? '' : 'btn-primary'}`} onClick={() => remove(safe.map(sel.finding))}>
              Clean Safe <span className="num opacity-70">{bytes(safeBytes)}</span>
            </button>
          </Tip>
        )}
      </ToolbarItems>

      {!list.length && !scanning ? <FactoryFresh /> : (
        <>
          <div className="th">
            <span className="w-[14px]" />
            {head('name', 'Name', 'flex-1 min-w-0')}
            <span className="w-[64px]" />
            {head('used', 'Last used', 'w-[96px]')}
            {head('size', 'Size', 'w-[128px] flex justify-end')}
            <span className="w-[20px]" />
          </div>
          <div className="scroll flex-1 min-h-0 pb-6 zebra">
            {!list.length && Array.from({ length: 8 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.1 }} /></div>)}
            {groups.map((g) => (
              <GroupRows key={g.meta.id} g={g} open={isOpen(g.meta.id)} onToggle={() => toggleOpen(g.meta.id)} max={max} />
            ))}
          </div>
        </>
      )}
    </div>
  );
};

const FactoryFresh = () => (
  <div className="h-full flex flex-col items-center justify-center text-center gap-2 pb-16">
    <span className="w-10 h-10 rounded-full flex items-center justify-center" style={{ background: 'var(--accent-soft)', color: 'var(--accent-text)' }}><Check size={20} strokeWidth={2.2} /></span>
    <div className="text-[17px] font-semibold mt-1">Factory fresh</div>
  </div>
);

const GroupRows: React.FC<{ g: Group; open: boolean; onToggle: () => void; max: number }> = ({ g, open, onToggle, max }) => {
  const picked = useStore((s) => g.items.reduce((a, f) => a + (s.selection.has(`f:${f.id}`) ? 1 : 0), 0));
  const setMany = useStore((s) => s.setMany);
  const { meta, items } = g;
  const all = items.filter((f) => !f.busy && f.action.type !== 'inspect').map(sel.finding);
  const regrows = items.every((f) => f.regrows);
  const onlyHeld = g.bytes === 0 && g.held > 0;
  return (
    <>
      <div className="tr grp group" onClick={onToggle}>
        <Checkbox checked={picked > 0 && picked === all.length} mixed={picked > 0 && picked < all.length} disabled={!all.length} onChange={(v) => setMany(all, v)} />
        <span className="flex-1 min-w-0 flex items-center gap-2">
          <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open ? 'rotate(90deg)' : undefined }} />
          <Tile meta={meta} />
          <Tip content={meta.blurb}><span className="truncate">{meta.label}</span></Tip>
          <span className="dim font-normal text-[11px] num">{items.length}</span>
          {regrows && <Tip content="Comes back by itself"><Repeat size={12} className="dim" /></Tip>}
        </span>
        <span className="w-[64px] flex justify-end" onClick={(e) => e.stopPropagation()}>{meta.id !== 'trash' && <RoutineToggle meta={meta} />}</span>
        <span className="w-[96px]" />
        <span className="w-[128px] text-right num" style={{ opacity: onlyHeld ? 0.45 : 1 }}>{bytes(onlyHeld ? g.held : g.bytes)}</span>
        <span className="w-[20px]" />
      </div>
      <AnimatePresence initial={false}>
        {open && items.map((f) => <FindingRow key={f.id} f={f} max={max} />)}
      </AnimatePresence>
    </>
  );
};

const Tile: React.FC<{ meta: CategoryMeta }> = ({ meta }) => (
  <span className="w-[18px] h-[18px] rounded-[5px] flex items-center justify-center shrink-0" style={{ background: tint(meta.color, 18), color: meta.color }}>
    <meta.icon size={11} strokeWidth={2} />
  </span>
);

const FindingRow: React.FC<{ f: Finding; max: number }> = ({ f, max }) => {
  const picked = useStore((s) => s.selection.has(`f:${f.id}`));
  const toggle = useStore((s) => s.toggle);
  const remove = useStore((s) => s.remove);
  const home = useStore((st) => st.boot?.home ?? '');
  const item = sel.finding(f);
  // In use, or only there to explain something (`inspect`, its reason in `locked`): not pickable.
  const unavailable = !!(item.busy || item.locked);
  const meta = CATEGORIES.find((c) => c.id === f.category);
  const row = (
    <div
      {...itemProps(item)}
      className={`tr group ${picked ? 'sel' : ''} ${f.busy ? 'off' : ''}`}
      onClick={() => !unavailable && toggle(item)}
    >
      {item.locked && !f.busy ? <Tip content={item.locked}><Info size={14} className="dim" /></Tip> : <Checkbox checked={picked} disabled={unavailable} onChange={() => toggle(item)} />}
      <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
        <Icon iconKey={f.icon} size={16} />
        <span className="truncate shrink-0 max-w-[50%]">{f.title}</span>
        {f.detail && <span className="muted truncate shrink-0 max-w-[30%] text-[12px]">{f.detail}</span>}
        {f.busy
          ? <span className="truncate text-[11px]" style={{ color: 'var(--warn)' }}>{f.busy}</span>
          : <Tip content={f.why} className="min-w-0"><span className="dim truncate text-[11px]">{where(f.paths, home)}</span></Tip>}
      </span>
      <span className="w-[64px] flex items-center justify-end gap-1.5 dim">
        {f.action.type === 'command' && <Tip content={<>Disko asks <b>{f.action.label}</b> to clean it</>}><Terminal size={12} /></Tip>}
        {f.admin && <Tip content="Needs your Mac password"><Lock size={12} /></Tip>}
        {f.action.type === 'evict' && <Tip content="Removes the local download. The cloud copy stays."><CloudDownload size={12} /></Tip>}
        {f.action.type === 'clear-downloads' && <Tip content="Clears download history after saving a backup to the Trash."><History size={12} /></Tip>}
        {item.trash && f.category !== 'trash' && <Tip content="Goes to the Trash, so you can put it back"><Trash2 size={12} /></Tip>}
      </span>
      <span className="w-[96px] muted text-[12px] truncate">{age(f.last_used)}</span>
      <span className="w-[128px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (f.bytes / max) * 100)}%`, background: picked ? 'var(--text)' : meta?.color ?? 'var(--muted)' }} /></span>
        {f.shared && f.shared > 1_000_000
          ? <Tip content={`Shows as ${bytes(f.bytes + f.shared)}, but copies elsewhere share ${bytes(f.shared)} of it. Removing it gives back ${bytes(f.bytes)}.`}><span className="w-[62px] text-right">{bytes(f.bytes)}</span></Tip>
          : <span className="w-[62px] text-right">{bytes(f.bytes)}</span>}
      </span>
      <span className="w-[20px] flex justify-end">
        {f.category !== 'trash' && !unavailable && (
          <Tip content={item.trash ? 'Move to Trash' : 'Remove'}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Remove" onClick={(e) => { e.stopPropagation(); remove([item]); }}>
              <X size={12} />
            </button>
          </Tip>
        )}
      </span>
    </div>
  );
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, height: 0, transition: { duration: 0.18 } }}>
      {f.busy ? <Tip content={f.busy} className="block">{row}</Tip> : row}
    </motion.div>
  );
};

/** "~/Documents/App/target", or "~/Documents/App + 2 more" for several places. */
export function where(paths: string[], home: string): string {
  if (!paths.length) return '';
  const short = (p: string) => (home && (p === home || p.startsWith(home + '/')) ? '~' + p.slice(home.length) : p);
  return paths.length === 1 ? short(paths[0]) : `${short(paths[0])} + ${paths.length - 1} more`;
}

const INTERVALS = [1, 2, 7, 14, 30];

/** A small clock: make this category a routine. Click the interval to change it. */
const RoutineToggle: React.FC<{ meta: CategoryMeta }> = ({ meta }) => {
  const memory = useStore((s) => s.memory);
  const routine = memory?.routines.find((r) => r.select.categories?.length === 1 && r.select.categories[0] === meta.id && !r.select.rules?.length);
  const on = !!routine?.enabled;
  const save = (r: Routine) => api.memoryUpdate({ type: 'set-routine', routine: r }).then((m) => useStore.setState({ memory: m }));
  const toggle = () => save(routine ? { ...routine, enabled: !routine.enabled } : {
    id: `routine-${meta.id}`, title: meta.label, select: { categories: [meta.id] }, every_days: meta.everyDays, min_age_days: meta.everyDays, enabled: true,
  });
  const cycle = () => {
    if (!routine) return;
    const next = INTERVALS[(INTERVALS.indexOf(routine.every_days) + 1) % INTERVALS.length] ?? 2;
    save({ ...routine, every_days: next, min_age_days: next });
  };
  return (
    <span className="flex items-center gap-0.5 font-normal">
      {on && (
        <Tip content="Change how often">
          <button onClick={cycle} className="num text-[11px] px-1 h-[18px] rounded-[4px] row-hover" style={{ color: 'var(--accent-text)' }}>
            {routine!.every_days === 1 ? 'daily' : `${routine!.every_days}d`}
          </button>
        </Tip>
      )}
      <Tip content={on ? 'Cleaned automatically. Click to stop.' : 'Clean this automatically'}>
        <button aria-label="Routine" onClick={toggle} className={`w-[20px] h-[20px] rounded-[5px] flex items-center justify-center row-hover ${on ? '' : 'opacity-0 group-hover:opacity-100'}`} style={{ color: on ? 'var(--accent-text)' : 'var(--dim)' }}>
          <Clock size={13} strokeWidth={on ? 2.2 : 1.7} />
        </button>
      </Tip>
    </span>
  );
};
