// Agents: every session your coding agents keep (Claude Code, Codex, T3 Code …) in one list,
// grouped by what to do with it: running now, left behind, worktrees already saved elsewhere,
// old, recent. Projects are a detail on the row, not a level to dig through. Codex threads are
// deleted the Codex way (its database stays right and shrinks); everything else goes to the
// Trash with Undo. What a tool keeps for all its sessions is listed at the end.
import React, { useMemo, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { AlertTriangle, ChevronRight, FolderOpen, GitBranch, MessageSquare, Search, Terminal, X, type LucideIcon } from 'lucide-react';
import { useStore, sel, type SelItem } from '../store';
import { api } from '../lib/api';
import { age, bytes, count, daysSince } from '../lib/format';
import { Glyph } from '../lib/icons';
import { Checkbox } from '../components/ui/Checkbox';
import { Tip } from '../components/ui/Tip';
import { itemProps } from '../lib/interact';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { AgentProject, AgentSession, AgentShared, AgentTool } from '../lib/types';

interface Row { tool: AgentTool; project: AgentProject; s: AgentSession; item: SelItem }
type GroupId = 'running' | 'left' | 'saved' | 'old' | 'recent';

const AGES = [
  { days: 7, label: '1 wk' },
  { days: 30, label: '1 mo' },
  { days: 90, label: '3 mo' },
];
const PAGE = 40;
const KIND_ICON: Record<string, LucideIcon> = { worktree: GitBranch, scratch: FolderOpen, session: MessageSquare };

const GROUPS: { id: GroupId; label: (d: number) => string; tip: string }[] = [
  { id: 'running', label: () => 'Running now', tip: 'In use right now. Never removed.' },
  { id: 'left', label: () => 'Left behind', tip: 'Nothing needs these any more: their project, thread or transcript is gone.' },
  { id: 'saved', label: () => 'Worktrees saved elsewhere', tip: 'Checkouts with nothing uncommitted and every commit pushed: the work lives on in Git.' },
  { id: 'old', label: (d) => `Older than ${d === 7 ? 'a week' : d === 30 ? 'a month' : '3 months'}`, tip: 'Not touched for a while.' },
  { id: 'recent', label: () => 'Recent', tip: 'Used lately.' },
];

const groupOf = (r: Row, days: number): GroupId => {
  const { s, project } = r;
  if (s.busy) return 'running';
  if (s.left_behind || project.missing) return 'left';
  if ((s.kind === 'worktree' || s.kind === 'scratch') && !s.warning) return 'saved';
  return daysSince(s.last_used) > days ? 'old' : 'recent';
};

/** Bulk selection never takes unsaved work or anything running. */
const bulkOk = (r: Row) => !r.s.busy && !r.s.warning;

export const Agents: React.FC = () => {
  const tools = useStore((s) => s.sessions);
  const setMany = useStore((s) => s.setMany);
  const [only, setOnly] = useState<string | null>(null);
  const [days, setDays] = useState(30);
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState<Set<GroupId>>(new Set(['running', 'left', 'saved', 'old']));

  const rows: Row[] = useMemo(() => {
    const out: Row[] = [];
    for (const t of tools ?? []) for (const p of t.projects) for (const s of p.sessions) out.push({ tool: t, project: p, s, item: sel.session(t, p, s) });
    return out;
  }, [tools]);
  const q = query.trim().toLowerCase();
  const shown = useMemo(
    () => rows.filter((r) => (!only || r.tool.tool === only) && (!q || (r.s.title ?? '').toLowerCase().includes(q) || r.project.name.toLowerCase().includes(q) || r.s.id.toLowerCase().includes(q))),
    [rows, only, q],
  );
  const groups = useMemo(() => {
    const m = new Map<GroupId, Row[]>();
    for (const r of shown) {
      const g = groupOf(r, days);
      if (!m.has(g)) m.set(g, []);
      m.get(g)!.push(r);
    }
    for (const list of m.values()) list.sort((a, b) => b.s.bytes - a.s.bytes);
    return GROUPS.filter((g) => m.has(g.id)).map((g) => ({ ...g, rows: m.get(g.id)! }));
  }, [shown, days]);

  const canGo = rows.filter((r) => !r.s.busy).reduce((a, r) => a + r.s.bytes, 0);
  const kept = (tools ?? []).filter((t) => !only || t.tool === only).flatMap((t) => (t.shared ?? []).map((x) => ({ tool: t, x })));
  const keptBytes = kept.reduce((a, k) => a + k.x.bytes, 0);
  const left = groups.find((g) => g.id === 'left')?.rows.filter(bulkOk) ?? [];
  const max = Math.max(1, ...shown.map((r) => r.s.bytes));
  const flip = (id: GroupId) => setOpen((s) => { const n = new Set(s); if (n.has(id)) n.delete(id); else n.add(id); return n; });

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>
        {tools ? <>{bytes(canGo)} in {count(rows.length)} sessions{keptBytes > 0 && <span className="ml-2">+ {bytes(keptBytes)} the tools keep</span>}</> : 'Looking at your agents…'}
      </ToolbarSub>
      <ToolbarItems>
        {(tools?.length ?? 0) > 1 && (
          <div className="seg">
            <button className={!only ? 'on seg-on' : ''} onClick={() => setOnly(null)}>All</button>
            {tools!.map((t) => (
              <Tip key={t.tool} content={`${t.name} · ${bytes(t.bytes)}`} side="bottom">
                <button className={only === t.tool ? 'on seg-on' : ''} onClick={() => setOnly(only === t.tool ? null : t.tool)} aria-label={t.name}>
                  <Glyph name={t.icon} size={14} />
                </button>
              </Tip>
            ))}
          </div>
        )}
        <div className="seg">
          {AGES.map((a) => <button key={a.days} className={days === a.days ? 'on seg-on' : ''} onClick={() => setDays(a.days)}>{a.label}</button>)}
        </div>
        <label className="field w-[170px]">
          <Search />
          <input id="agents-search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search" spellCheck={false} />
          {query && <button aria-label="Clear" onClick={() => setQuery('')}><X size={12} className="dim" /></button>}
        </label>
        {left.length > 0 && (
          <Tip content="Everything nothing needs any more" side="bottom">
            <button className="btn btn-primary" onClick={() => setMany(left.map((r) => r.item), true)}>
              Select Left Behind <span className="num opacity-80">{bytes(left.reduce((a, r) => a + r.s.bytes, 0))}</span>
            </button>
          </Tip>
        )}
      </ToolbarItems>

      <div className="th">
        <span className="w-[14px]" />
        <span className="flex-1">Session</span>
        <span className="w-[96px]">Last active</span>
        <span className="w-[128px] text-right">Size</span>
        <span className="w-[20px]" />
      </div>
      <div className="scroll flex-1 min-h-0 pb-6">
        {!tools && Array.from({ length: 10 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.08 }} /></div>)}
        {tools && rows.length === 0 && <div className="py-20 text-center muted text-[13px]">No coding-agent sessions on this Mac.</div>}
        {groups.map((g) => (
          <Group key={g.id} id={g.id} label={g.label(days)} tip={g.tip} rows={g.rows} open={open.has(g.id) || !!q} onToggle={() => flip(g.id)} max={max} />
        ))}
        {kept.length > 0 && <Kept items={kept} />}
      </div>
    </div>
  );
};

const Group: React.FC<{ id: GroupId; label: string; tip: string; rows: Row[]; open: boolean; onToggle: () => void; max: number }> = ({ id, label, tip, rows, open, onToggle, max }) => {
  const [limit, setLimit] = useState(PAGE);
  const bulk = id === 'running' ? [] : rows.filter(bulkOk).map((r) => r.item);
  const picked = useStore((s) => bulk.reduce((a, i) => a + (s.selection.has(i.key) ? 1 : 0), 0));
  const setMany = useStore((s) => s.setMany);
  const total = rows.reduce((a, r) => a + r.s.bytes, 0);
  return (
    <div className="zebra">
      <div className="tr grp" onClick={onToggle}>
        <Checkbox checked={picked > 0 && picked === bulk.length} mixed={picked > 0 && picked < bulk.length} disabled={!bulk.length} onChange={(v) => setMany(bulk, v)} title={bulk.length < rows.length && id !== 'running' ? 'Selects everything without unsaved work' : undefined} />
        <span className="flex-1 min-w-0 flex items-center gap-2">
          <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open ? 'rotate(90deg)' : undefined }} />
          {id === 'running' && <span className="w-1.5 h-1.5 rounded-full shrink-0" style={{ background: 'var(--ok)', animation: 'breathe 1.6s ease-in-out infinite' }} />}
          <Tip content={tip}><span className="truncate">{label}</span></Tip>
          <span className="dim font-normal text-[11px] num">{count(rows.length)}</span>
        </span>
        <span className="w-[96px]" />
        <span className="w-[128px] text-right num" style={{ opacity: id === 'running' ? 0.45 : 1 }}>{bytes(total)}</span>
        <span className="w-[20px]" />
      </div>
      <AnimatePresence initial={false}>
        {open && rows.slice(0, limit).map((r) => <SessionRow key={r.item.key} r={r} max={max} />)}
      </AnimatePresence>
      {open && rows.length > limit && (
        <button className="tr w-full text-[12px] muted hover:text-[var(--text)]" onClick={() => setLimit((l) => l + PAGE * 4)}>
          <span className="w-[14px]" /><span className="pl-[20px]">Show {count(Math.min(rows.length - limit, PAGE * 4))} more of {count(rows.length - limit)}</span>
        </button>
      )}
    </div>
  );
};

const SessionRow: React.FC<{ r: Row; max: number }> = ({ r, max }) => {
  const { tool, project, s, item } = r;
  const picked = useStore((st) => st.selection.has(item.key));
  const toggle = useStore((st) => st.toggle);
  const remove = useStore((st) => st.remove);
  const K = KIND_ICON[s.kind] ?? MessageSquare;
  const note = s.busy
    ? <span className="truncate text-[11px]" style={{ color: 'var(--ok)' }}>{s.busy}</span>
    : s.warning
      ? <span className="truncate text-[11px] flex items-center gap-1" style={{ color: 'var(--warn)' }}><AlertTriangle size={11} className="shrink-0" />{s.warning}</span>
      : s.left_behind || project.missing
        ? <span className="truncate text-[11px] dim">{s.left_behind ?? 'Its project folder is gone'}</span>
        : null;
  const parts = [
    s.native ? `${s.native}: Codex removes its transcript and history together. No Undo.` : 'Goes to the Trash, so you can put it back.',
    s.db_bytes ? `${bytes(s.db_bytes)} of it is in ${tool.name}'s database.` : '',
  ].filter(Boolean).join(' ');
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, height: 0, transition: { duration: 0.18 } }}>
      <div {...itemProps(s.busy ? null : item, { path: s.paths[0] })} className={`tr group ${picked ? 'sel' : ''} ${s.busy ? 'off' : ''}`} onClick={() => !s.busy && toggle(item)}>
        <Checkbox checked={picked} disabled={!!s.busy} onChange={() => toggle(item)} title={s.busy} />
        <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
          <Tip content={tool.name}><span className="shrink-0 flex"><Glyph name={tool.icon} size={16} /></span></Tip>
          <K size={13} strokeWidth={1.8} className="dim shrink-0" />
          <span className="truncate shrink-0 max-w-[45%]">{s.title ?? (s.kind === 'session' ? project.name : item.title)}</span>
          <span className="muted truncate shrink-0 max-w-[22%] text-[12px]">{project.name}</span>
          {note}
        </span>
        <Tip content={s.started ? `Started ${age(s.started)}` : 'Last change'}>
          <span className="w-[96px] muted text-[12px] truncate">{s.last_used ? age(s.last_used) : '—'}</span>
        </Tip>
        <Tip content={parts}>
          <span className="w-[128px] flex items-center justify-end gap-2 num">
            <span className="sizebar"><i style={{ width: `${Math.max(3, (s.bytes / max) * 100)}%`, background: picked ? 'rgba(255,255,255,.75)' : 'var(--accent)' }} /></span>
            <span className="w-[62px] text-right">{bytes(s.bytes)}</span>
          </span>
        </Tip>
        <span className="w-[20px] flex justify-end">
          {/* Native deletes are permanent: they go through the status bar's press-and-hold. */}
          {!s.busy && !s.native && (
            <Tip content="Move to Trash">
              <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Remove" onClick={(e) => { e.stopPropagation(); remove([item]); }}>
                <X size={12} />
              </button>
            </Tip>
          )}
        </span>
      </div>
    </motion.div>
  );
};

/** What each tool keeps for all its sessions: databases, packages, logs. Removable pieces can be picked. */
const Kept: React.FC<{ items: { tool: AgentTool; x: AgentShared }[] }> = ({ items }) => {
  const [open, setOpen] = useState(false);
  const toggle = useStore((s) => s.toggle);
  const selection = useStore((s) => s.selection);
  const list = items.filter((k) => k.x.bytes > 0).sort((a, b) => b.x.bytes - a.x.bytes);
  const max = Math.max(1, ...list.map((k) => k.x.bytes));
  return (
    <div className="zebra mt-3">
      <div className="tr grp" onClick={() => setOpen((v) => !v)}>
        <span className="w-[14px]" />
        <span className="flex-1 min-w-0 flex items-center gap-2">
          <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open ? 'rotate(90deg)' : undefined }} />
          <Tip content="Databases, packages and settings each tool keeps for all its sessions"><span>Kept by the tools</span></Tip>
          <span className="dim font-normal text-[11px] num">{list.length}</span>
        </span>
        <span className="w-[96px]" />
        <span className="w-[128px] text-right num muted">{bytes(list.reduce((a, k) => a + k.x.bytes, 0))}</span>
        <span className="w-[20px]" />
      </div>
      {open && list.map(({ tool, x }) => {
        const removable = x.paths.length > 0;
        const item = removable ? sel.paths(`k:${tool.tool}:${x.label}`, `${tool.name} ${x.label.toLowerCase()}`, x.paths, x.bytes, tool.icon) : null;
        const picked = !!item && selection.has(item.key);
        const doctor = tool.tool === 't3code' && x.why.includes('t3 doctor');
        return (
          <div key={tool.tool + x.label} {...itemProps(item)} className={`tr group ${picked ? 'sel' : ''}`} onClick={() => item && toggle(item)}>
            <Checkbox checked={picked} disabled={!removable} onChange={() => item && toggle(item)} title={removable ? undefined : `${tool.name} manages it`} />
            <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
              <Glyph name={tool.icon} size={16} />
              <span className="truncate shrink-0">{x.label}</span>
              <Tip content={x.why} className="min-w-0"><span className="dim truncate text-[11px]">{x.why}</span></Tip>
            </span>
            <span className="w-[96px]" onClick={(e) => e.stopPropagation()}>
              {doctor && (
                <Tip content="Opens Terminal with T3's own repair. Quit T3 Code first.">
                  <button className="btn btn-sm" onClick={() => api.t3DoctorFix()}><Terminal size={12} /> Reclaim</button>
                </Tip>
              )}
            </span>
            <span className="w-[128px] flex items-center justify-end gap-2 num">
              <span className="sizebar"><i style={{ width: `${Math.max(3, (x.bytes / max) * 100)}%`, background: 'var(--muted)' }} /></span>
              <span className="w-[62px] text-right">{bytes(x.bytes)}</span>
            </span>
            <span className="w-[20px]" />
          </div>
        );
      })}
    </div>
  );
};
