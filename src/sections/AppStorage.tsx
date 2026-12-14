import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Check, ChevronLeft, ChevronRight, Lock, Repeat, Terminal, Trash2, X } from 'lucide-react';
import { useStore, sel } from '../store';
import { api } from '../lib/api';
import { age, bytes } from '../lib/format';
import { Glyph, Icon } from '../lib/icons';
import { Checkbox } from '../components/ui/Checkbox';
import { itemProps } from '../lib/interact';
import { Tip } from '../components/ui/Tip';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { AppInfo, AppStorage, Finding, StorageGroup } from '../lib/types';

type Sort = 'size' | 'used';

/**
 * One app's storage page inside the Apps section: every simulator, runtime, cache … as rows the
 * user picks from. Rows are findings, so the global selection and the status bar remove them the
 * same way as clutter: one tap, Trash + Undo for anything that isn't rebuildable.
 */
export const AppStorageView: React.FC<{ app: AppInfo; onBack: () => void }> = ({ app, onBack }) => {
  const [data, setData] = useState<AppStorage | null | undefined>(undefined);
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [sort, setSort] = useState<Sort>('size');
  const remove = useStore((s) => s.remove);

  const load = useCallback(() => {
    api.appStorage(app.path).then((d) => { setData(d); setHidden(new Set()); }).catch(() => setData((d) => d ?? null));
  }, [app.path]);
  useEffect(() => { setData(undefined); load(); }, [load]);

  // Rows vanish the moment a removal starts (from the SelectionBar or a row's own button), and the
  // page reloads when it's done so sizes are true and anything that stayed comes back.
  useEffect(() => useStore.subscribe((s, prev) => {
    if (s.busyRemoving && !prev.busyRemoving) {
      const gone = [...prev.selection.keys()].filter((k) => k.startsWith('f:') && !s.selection.has(k)).map((k) => k.slice(2));
      if (gone.length) setHidden((h) => new Set([...h, ...gone]));
    }
    if (!s.busyRemoving && prev.busyRemoving) load();
  }), [load]);

  const hide = (ids: string[]) => setHidden((h) => new Set([...h, ...ids]));
  const removeNow = (items: Finding[]) => {
    const todo = items.filter((f) => !f.busy);
    hide(todo.map((f) => f.id));
    remove(todo.map(sel.finding));
  };

  const groups = useMemo(() => {
    if (!data) return [];
    const order = (a: Finding, b: Finding) => sort === 'size'
      ? b.bytes - a.bytes
      : (!!a.busy === !!b.busy ? (a.last_used ?? 0) - (b.last_used ?? 0) : a.busy ? 1 : -1);
    return data.groups
      .map((g) => {
        const items = g.items.filter((f) => !hidden.has(f.id));
        return { ...g, items: g.id === 'simulators' && sort === 'size' ? items : [...items].sort(order), bytes: items.reduce((a, f) => a + f.bytes, 0) };
      })
      .filter((g) => g.items.length > 0);
  }, [data, hidden, sort]);
  const total = groups.reduce((a, g) => a + g.bytes, 0);
  const count = groups.reduce((a, g) => a + g.items.length, 0);
  const safe = groups.flatMap((g) => g.items).filter((f) => f.safety === 'safe' && !f.busy);
  const safeBytes = safe.reduce((a, f) => a + f.bytes, 0);

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>
        <span className="no-drag inline-flex items-center gap-1">
          <button className="inline-flex items-center gap-0.5 h-5 pl-0.5 pr-1.5 rounded-[5px] row-hover" onClick={onBack}><ChevronLeft size={14} /> Apps</button>
          <ChevronRight size={11} className="opacity-60" />
          <Icon iconKey={app.icon} size={14} />
          <span style={{ color: 'var(--text)' }}>{app.name}</span>
          {data?.app.version && <span>{data.app.version}</span>}
          {data !== undefined && <span className="ml-1.5">{bytes(total)} · {count} {count === 1 ? 'item' : 'items'}</span>}
        </span>
      </ToolbarSub>
      <ToolbarItems>
        {data && (
          <>
            <div className="seg no-drag">
              {(['size', 'used'] as Sort[]).map((k) => (
                <button key={k} onClick={() => setSort(k)} className={sort === k ? 'on seg-on' : ''}>{k === 'size' ? 'Biggest' : 'Least Used'}</button>
              ))}
            </div>
            {safe.length > 1 && (
              <Tip content="Everything here your tools rebuild by themselves" side="bottom">
                <button className="btn" onClick={() => removeNow(safe)}>Clean Rebuildable <span className="num opacity-70">{bytes(safeBytes)}</span></button>
              </Tip>
            )}
          </>
        )}
      </ToolbarItems>

      {data === null && <div className="muted py-16 text-center">Couldn’t read what {app.name} keeps.</div>}
      {data && !groups.length && (
        <div className="flex-1 flex flex-col items-center justify-center gap-2 pb-16">
          <span className="w-10 h-10 rounded-full flex items-center justify-center" style={{ background: 'var(--accent-soft)', color: 'var(--accent-text)' }}><Check size={20} strokeWidth={2.2} /></span>
          <div className="text-[17px] font-semibold mt-1">Nothing to sort out</div>
        </div>
      )}
      {(data === undefined || (data && groups.length > 0)) && (
        <>
          <div className="th">
            <span className="w-[14px]" />
            <span className="flex-1">Name</span>
            <span className="w-[64px]" />
            <span className="w-[96px]">Last used</span>
            <span className="w-[128px] text-right">Size</span>
            <span className="w-[20px]" />
          </div>
          <div className="scroll flex-1 min-h-0 pb-6 zebra">
            {data === undefined && Array.from({ length: 8 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.1 }} /></div>)}
            {groups.map((g) => <GroupRows key={g.id} g={g} onRemove={removeNow} max={Math.max(1, ...groups.flatMap((x) => x.items.map((f) => f.bytes)))} />)}
          </div>
        </>
      )}
    </div>
  );
};

const GroupRows: React.FC<{ g: StorageGroup; onRemove: (items: Finding[]) => void; max: number }> = ({ g, onRemove, max }) => {
  const picked = useStore((s) => g.items.reduce((a, f) => a + (s.selection.has(`f:${f.id}`) ? 1 : 0), 0));
  const setMany = useStore((s) => s.setMany);
  const all = g.items.filter((f) => !f.busy).map(sel.finding);
  const bytesNow = g.items.reduce((a, f) => a + f.bytes, 0);
  return (
    <>
      <div className="tr grp">
        <Checkbox checked={picked > 0 && picked === all.length} mixed={picked > 0 && picked < all.length} disabled={!all.length} onChange={(v) => setMany(all, v)} />
        <span className="flex-1 min-w-0 flex items-center gap-2">
          <Glyph name={g.icon} size={18} />
          <span className="truncate">{g.title}</span>
          <span className="dim font-normal text-[11px] num">{g.items.length}</span>
          {g.note && <span className="dim font-normal text-[11px] truncate">{g.note}</span>}
        </span>
        <span className="w-[64px]" />
        <span className="w-[96px]" />
        <span className="w-[128px] text-right num">{bytes(bytesNow)}</span>
        <span className="w-[20px]" />
      </div>
      <AnimatePresence initial={false}>
        {g.items.map((f) => <ItemRow key={f.id} f={f} onRemove={onRemove} max={max} />)}
      </AnimatePresence>
    </>
  );
};

const ItemRow: React.FC<{ f: Finding; onRemove: (items: Finding[]) => void; max: number }> = ({ f, onRemove, max }) => {
  const picked = useStore((s) => s.selection.has(`f:${f.id}`));
  const toggle = useStore((s) => s.toggle);
  const item = sel.finding(f);
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, height: 0, transition: { duration: 0.18 } }}>
      <div {...itemProps(item)} className={`tr group ${picked ? 'sel' : ''} ${f.busy ? 'off' : ''}`} onClick={() => !f.busy && toggle(item)}>
        <Checkbox checked={picked} disabled={!!f.busy} onChange={() => toggle(item)} />
        <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
          <Icon iconKey={f.icon} size={16} />
          <span className="truncate shrink-0 max-w-[55%]">{f.title}</span>
          {(f.busy || f.detail) && <span className="truncate text-[11px]" style={{ color: f.busy ? 'var(--warn)' : 'var(--dim)' }}>{f.busy ?? f.detail}</span>}
        </span>
        <span className="w-[64px] flex items-center justify-end gap-1.5 dim">
          {f.action.type === 'command' && <Tip content={<>Removed with <b>{f.action.label}</b>, not by touching its files</>}><Terminal size={12} /></Tip>}
          {f.regrows && <Tip content="Comes back by itself"><Repeat size={12} /></Tip>}
          {f.admin && <Tip content="Needs your Mac password"><Lock size={12} /></Tip>}
          {f.safety === 'review' && f.action.type === 'trash' && <Tip content="Goes to the Trash, so you can put it back"><Trash2 size={12} /></Tip>}
        </span>
        <span className="w-[96px] muted text-[12px] truncate">{age(f.last_used)}</span>
        <span className="w-[128px] flex items-center justify-end gap-2 num">
          <span className="sizebar"><i style={{ width: `${Math.max(3, (f.bytes / max) * 100)}%`, background: picked ? 'var(--text)' : 'var(--accent-text)', opacity: picked ? 1 : 0.7 }} /></span>
          <span className="w-[62px] text-right">{bytes(f.bytes)}</span>
        </span>
        <span className="w-[20px] flex justify-end">
          {!f.busy && (
            <Tip content="Remove">
              <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Remove" onClick={(e) => { e.stopPropagation(); onRemove([f]); }}>
                <X size={12} />
              </button>
            </Tip>
          )}
        </span>
      </div>
    </motion.div>
  );
};
