// Large Files: your biggest single files, on their own page (not on the map). Sorted by size,
// filtered by kind and a size floor. Removing moves to the Trash (Undo); files in iCloud Drive
// or a cloud folder can be offloaded instead (kept in the cloud, local copy freed).
import React, { useMemo, useState } from 'react';
import {
  Archive, Box, BrainCircuit, CloudDownload, Disc3, FileQuestion, FileText, Film, FolderSearch, Image, Music, Search, X,
  type LucideIcon,
} from 'lucide-react';
import { useStore, sel, isGone } from '../store';
import { age, bytes, count, daysSince } from '../lib/format';
import { tint } from '../lib/categories';
import { Checkbox } from '../components/ui/Checkbox';
import { Tip } from '../components/ui/Tip';
import { itemProps } from '../lib/interact';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { LargeFile } from '../lib/types';

type Kind = LargeFile['kind'];
type SortKey = 'size' | 'name' | 'opened';

const KINDS: { id: Kind; label: string; icon: LucideIcon; color: string }[] = [
  { id: 'video', label: 'Videos', icon: Film, color: '#a57fb2' },
  { id: 'disk-image', label: 'Disk images', icon: Disc3, color: '#6e8dcf' },
  { id: 'installer', label: 'Installers', icon: Box, color: '#6fa588' },
  { id: 'archive', label: 'Archives', icon: Archive, color: '#b99a62' },
  { id: 'model', label: 'AI models', icon: BrainCircuit, color: '#9aa66a' },
  { id: 'audio', label: 'Audio', icon: Music, color: '#c07990' },
  { id: 'image', label: 'Images', icon: Image, color: '#5c9fa6' },
  { id: 'document', label: 'Documents', icon: FileText, color: '#8f9fc0' },
  { id: 'other', label: 'Other', icon: FileQuestion, color: '#8a909c' },
];
const KIND = Object.fromEntries(KINDS.map((k) => [k.id, k])) as Record<Kind, (typeof KINDS)[number]>;

const FLOORS = [
  { min: 100e6, label: '100 MB' },
  { min: 1e9, label: '1 GB' },
  { min: 5e9, label: '5 GB' },
];

/** Six months without being opened: probably forgotten. */
const STALE_DAYS = 180;

function where(p: string, home: string) {
  const dir = p.slice(0, p.lastIndexOf('/'));
  const short = home && dir.startsWith(home) ? `~${dir.slice(home.length)}` : dir;
  return short
    .replace('~/Library/Mobile Documents/com~apple~CloudDocs', 'iCloud Drive')
    .replace(/~\/Library\/CloudStorage\/([^/-]+)[^/]*/, (_, a: string) => a);
}

export const LargeFiles: React.FC = () => {
  const large = useStore((s) => s.large);
  const gone = useStore((s) => s.gone);
  const setMany = useStore((s) => s.setMany);
  const [kind, setKind] = useState<Kind | null>(null);
  const [floor, setFloor] = useState(FLOORS[0].min);
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: 'size', desc: true });

  const visible = useMemo(() => (large ?? []).filter((f) => f.bytes >= floor && !isGone(gone, f.path)), [large, floor, gone]);
  const kinds = useMemo(() => KINDS.map((k) => ({ ...k, n: visible.filter((f) => f.kind === k.id).length })).filter((k) => k.n > 0), [visible]);
  const rows = useMemo(() => {
    const q = query.trim().toLowerCase();
    const dir = sort.desc ? -1 : 1;
    return visible
      .filter((f) => (!kind || f.kind === kind) && (!q || f.path.toLowerCase().includes(q)))
      .sort((a, b) => sort.key === 'name' ? dir * a.name.localeCompare(b.name) : sort.key === 'opened' ? dir * ((a.opened ?? a.modified ?? 0) - (b.opened ?? b.modified ?? 0)) : dir * (a.bytes - b.bytes));
  }, [visible, kind, query, sort]);
  const total = rows.reduce((a, f) => a + f.bytes, 0);
  const max = Math.max(1, ...rows.map((f) => f.bytes));
  const stale = rows.filter((f) => !f.protected && daysSince(f.opened ?? f.modified) > STALE_DAYS);
  const head = (key: SortKey, label: string, cls: string) => (
    <span className={cls}>
      <button className={sort.key === key ? 'on' : ''} onClick={() => setSort((s) => ({ key, desc: s.key === key ? !s.desc : key !== 'name' }))}>
        {label}{sort.key === key && <span className="text-[9px]">{sort.desc ? '▼' : '▲'}</span>}
      </button>
    </span>
  );

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>{large ? `${bytes(total)} · ${count(rows.length)} files` : 'Measuring…'}</ToolbarSub>
      <ToolbarItems>
        <div className="seg">
          {FLOORS.map((f) => <button key={f.min} className={floor === f.min ? 'on seg-on' : ''} onClick={() => setFloor(f.min)}>{f.label}+</button>)}
        </div>
        <label className="field w-[180px]">
          <Search />
          <input id="large-search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search" spellCheck={false} />
          {query && <button aria-label="Clear" onClick={() => setQuery('')}><X size={12} className="dim" /></button>}
        </label>
        {stale.length > 0 && (
          <Tip content={`Every file here you haven’t opened in 6 months: ${count(stale.length)} files`} side="bottom">
            <button className="btn" onClick={() => setMany(stale.map(sel.file), true)}>
              Select Unopened <span className="num opacity-70">{bytes(stale.reduce((a, f) => a + f.bytes, 0))}</span>
            </button>
          </Tip>
        )}
      </ToolbarItems>

      {/* What kind of files: one filter per kind, with how many. */}
      {kinds.length > 1 && (
        <div className="flex items-center gap-1 px-5 h-[34px] shrink-0 overflow-x-auto" style={{ borderBottom: '1px solid var(--line)' }}>
          <KindChip active={!kind} label="All" n={visible.length} onClick={() => setKind(null)} />
          {kinds.map((k) => <KindChip key={k.id} active={kind === k.id} label={k.label} n={k.n} icon={k.icon} color={k.color} onClick={() => setKind(kind === k.id ? null : k.id)} />)}
        </div>
      )}

      {large && rows.length === 0 ? (
        <div className="h-full flex flex-col items-center justify-center gap-2 pb-16 muted text-[13px]">
          <FolderSearch size={24} strokeWidth={1.5} />
          {query || kind ? 'Nothing matches.' : `No files of ${FLOORS.find((f) => f.min === floor)?.label} or more.`}
        </div>
      ) : (
        <>
          <div className="th">
            <span className="w-[14px]" />
            {head('name', 'Name', 'flex-1 min-w-0')}
            {head('opened', 'Last opened', 'w-[110px]')}
            {head('size', 'Size', 'w-[128px] flex justify-end')}
            <span className="w-[44px]" />
          </div>
          <div className="scroll flex-1 min-h-0 pb-6 zebra">
            {!large && Array.from({ length: 10 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.08 }} /></div>)}
            {rows.map((f) => <FileRow key={f.path} f={f} max={max} />)}
          </div>
        </>
      )}
    </div>
  );
};

const KindChip: React.FC<{ active: boolean; label: string; n: number; icon?: LucideIcon; color?: string; onClick: () => void }> = ({ active, label, n, icon: I, color, onClick }) => (
  <button
    onClick={onClick}
    className="h-[22px] px-2 rounded-[6px] flex items-center gap-1.5 text-[12px] shrink-0"
    style={{ background: active ? 'var(--panel-3)' : undefined, color: active ? 'var(--text)' : 'var(--muted)' }}
  >
    {I && <I size={13} strokeWidth={1.8} style={{ color }} />}
    {label}<span className="dim num">{n}</span>
  </button>
);

const FileRow: React.FC<{ f: LargeFile; max: number }> = ({ f, max }) => {
  const item = sel.file(f);
  const picked = useStore((s) => s.selection.has(item.key));
  const offloading = useStore((s) => s.offloading.has(f.path));
  const home = useStore((s) => s.boot?.home ?? '');
  const toggle = useStore((s) => s.toggle);
  const remove = useStore((s) => s.remove);
  const offload = useStore((s) => s.offload);
  const k = KIND[f.kind] ?? KIND.other;
  const last = f.opened ?? f.modified;
  const stale = daysSince(last) > STALE_DAYS;
  return (
    <div
      {...itemProps(item, { path: f.path })}
      onMouseEnter={() => useStore.getState().setHover(f.path)}
      onMouseLeave={() => useStore.getState().setHover(null)}
      onClick={() => !f.protected && toggle(item)}
      className={`tr group ${picked ? 'sel' : ''} ${f.protected ? 'off' : ''}`}
    >
      <Checkbox checked={picked} disabled={f.protected} onChange={() => toggle(item)} title={f.protected ? 'Protected' : undefined} />
      <span className="flex-1 min-w-0 flex items-center gap-2">
        <span className="w-[16px] h-[16px] rounded-[4px] flex items-center justify-center shrink-0" style={{ background: tint(k.color, 18), color: k.color }}>
          <k.icon size={11} strokeWidth={2} />
        </span>
        <span className="truncate shrink-0 max-w-[55%]">{f.name}</span>
        <span className="dim truncate text-[11px]">{where(f.path, home)}</span>
        {f.cloud && <Tip content="In the cloud: offload it to free the space and keep the file"><CloudDownload size={12} className="muted shrink-0" /></Tip>}
      </span>
      <Tip content={f.opened ? `Opened ${age(f.opened)}` : `Changed ${age(f.modified)}`}>
        <span className="w-[110px] text-[12px] truncate" style={{ color: stale ? 'var(--warn)' : 'var(--muted)' }}>{age(last)}</span>
      </Tip>
      <span className="w-[128px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (f.bytes / max) * 100)}%`, background: picked ? 'var(--text)' : k.color }} /></span>
        <span className="w-[62px] text-right">{bytes(f.bytes)}</span>
      </span>
      <span className="w-[44px] flex justify-end gap-1">
        {f.cloud && (
          <Tip content="Keep it only in the cloud">
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Offload" disabled={offloading} onClick={(e) => { e.stopPropagation(); offload([f.path]); }}>
              <CloudDownload size={12} />
            </button>
          </Tip>
        )}
        {!f.protected && (
          <Tip content="Move to Trash">
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Move to Trash" onClick={(e) => { e.stopPropagation(); remove([item]); }}>
              <X size={12} />
            </button>
          </Tip>
        )}
      </span>
    </div>
  );
};
