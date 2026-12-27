// Every Git worktree on the disk, by repository. Finished ones (merged, nothing unsaved) can go:
// Git removes the extra checkout, the branch stays. The others say what would be lost.
import React, { useMemo, useState } from 'react';
import { ChevronRight, CloudUpload, GitBranch, GitMerge, GitPullRequestArrow, Lock, PencilLine, Play, Search, X, type LucideIcon } from 'lucide-react';
import { useStore, sel, isGone, type SelItem } from '../store';
import { age, bytes, count } from '../lib/format';
import { Checkbox } from '../components/ui/Checkbox';
import { Tip } from '../components/ui/Tip';
import { itemProps } from '../lib/interact';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { Finding, Worktree } from '../lib/types';

const STATE: Record<Worktree['state'], { icon: LucideIcon; color: string; label: string }> = {
  finished: { icon: GitMerge, color: 'var(--ok)', label: 'Finished' },
  active: { icon: Play, color: 'var(--accent-text)', label: 'In use' },
  unsaved: { icon: PencilLine, color: 'var(--warn)', label: 'Unsaved work' },
  unpushed: { icon: CloudUpload, color: 'var(--warn)', label: 'Not pushed' },
  unmerged: { icon: GitPullRequestArrow, color: 'var(--muted)', label: 'Not merged' },
  kept: { icon: Lock, color: 'var(--dim)', label: 'Kept' },
};

/** What selecting a worktree means: its finding when it's finished, otherwise why it stays. */
const pick = (w: Worktree, findings: Record<string, Finding>): SelItem => {
  const f = w.finding ? findings[w.finding] : undefined;
  if (f) return sel.finding(f);
  return { key: `w:${w.path}`, kind: 'path', paths: [w.path], bytes: w.bytes, title: w.name, category: 'agent-data', safety: 'review', locked: w.note };
};

export const Worktrees: React.FC = () => {
  const list = useStore((s) => s.worktrees);
  const findings = useStore((s) => s.findings);
  const gone = useStore((s) => s.gone);
  const remove = useStore((s) => s.remove);
  const hasSelection = useStore((s) => s.selection.size > 0);
  const [query, setQuery] = useState('');
  const [only, setOnly] = useState(false);
  const [closed, setClosed] = useState<Set<string>>(new Set());

  const all = useMemo(() => (list ?? []).filter((w) => !isGone(gone, w.path)), [list, gone]);
  const repos = useMemo(() => {
    const q = query.trim().toLowerCase();
    const m = new Map<string, Worktree[]>();
    for (const w of all) {
      if (only && w.state !== 'finished') continue;
      if (q && !`${w.repo_name} ${w.name} ${w.path}`.toLowerCase().includes(q)) continue;
      m.set(w.repo, [...(m.get(w.repo) ?? []), w]);
    }
    return [...m.values()]
      .map((ws) => ({ name: ws[0].repo_name, repo: ws[0].repo, ws: ws.sort((a, b) => Number(b.state === 'finished') - Number(a.state === 'finished') || b.bytes - a.bytes), bytes: ws.reduce((a, w) => a + w.bytes, 0) }))
      .sort((a, b) => b.bytes - a.bytes);
  }, [all, query, only]);
  const done = all.map((w) => (w.state === 'finished' ? pick(w, findings) : null)).filter((i): i is SelItem => !!i && !i.locked && !i.busy);
  const max = Math.max(1, ...all.map((w) => w.bytes));

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>{list ? `${bytes(all.reduce((a, w) => a + w.bytes, 0))} · ${count(all.length)} worktrees` : 'Asking Git…'}</ToolbarSub>
      <ToolbarItems>
        <div className="seg">
          <button className={only ? '' : 'on seg-on'} onClick={() => setOnly(false)}>All</button>
          <button className={only ? 'on seg-on' : ''} onClick={() => setOnly(true)}>Finished</button>
        </div>
        <label className="field w-[160px]">
          <Search />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search" spellCheck={false} />
          {query && <button aria-label="Clear" onClick={() => setQuery('')}><X size={12} className="dim" /></button>}
        </label>
        {done.length > 0 && (
          <Tip content="Merged, nothing unsaved. Git removes the extra checkouts; every branch stays." side="bottom">
            <button className={`btn ${hasSelection ? '' : 'btn-primary'}`} onClick={() => remove(done)}>
              Remove {count(done.length)} Finished <span className="num opacity-70">{bytes(done.reduce((a, i) => a + i.bytes, 0))}</span>
            </button>
          </Tip>
        )}
      </ToolbarItems>
      {list && repos.length === 0 ? (
        <div className="h-full flex flex-col items-center justify-center gap-2 pb-16 muted">
          <GitBranch size={24} strokeWidth={1.5} />{query || only ? 'Nothing matches.' : 'No worktrees.'}
        </div>
      ) : (
        <>
          <div className="th">
            <span className="w-[14px]" /><span className="flex-1 min-w-0">Branch</span><span className="w-[190px]">State</span>
            <span className="w-[96px]">Last used</span><span className="w-[128px] text-right">Size</span><span className="w-[20px]" />
          </div>
          <div className="scroll flex-1 min-h-0 pb-6 zebra">
            {!list && Array.from({ length: 10 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.08 }} /></div>)}
            {repos.map((r) => {
              const open = !closed.has(r.repo) || !!query.trim();
              return (
                <React.Fragment key={r.repo}>
                  <RepoRow name={r.name} ws={r.ws} total={r.bytes} open={open} onToggle={() => setClosed((c) => { const n = new Set(c); if (n.has(r.repo)) n.delete(r.repo); else n.add(r.repo); return n; })} />
                  {open && r.ws.map((w) => <Row key={w.path} w={w} max={max} />)}
                </React.Fragment>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
};

const RepoRow: React.FC<{ name: string; ws: Worktree[]; total: number; open: boolean; onToggle: () => void }> = ({ name, ws, total, open, onToggle }) => {
  const findings = useStore((s) => s.findings);
  const selection = useStore((s) => s.selection);
  const setMany = useStore((s) => s.setMany);
  const items = ws.map((w) => pick(w, findings)).filter((i) => !i.locked && !i.busy);
  const picked = items.filter((i) => selection.has(i.key)).length;
  return (
    <div className="tr grp" onClick={onToggle}>
      <Checkbox checked={picked > 0 && picked === items.length} mixed={picked > 0 && picked < items.length} disabled={!items.length} onChange={(v) => setMany(items, v)} />
      <span className="flex-1 min-w-0 flex items-center gap-2">
        <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open ? 'rotate(90deg)' : undefined }} />
        <span className="truncate">{name}</span><span className="dim font-normal text-[11px] num">{ws.length}</span>
      </span>
      <span className="w-[190px] font-normal text-[12px] num" style={{ color: 'var(--ok)' }}>{items.length > 0 ? `${items.length} finished` : ''}</span>
      <span className="w-[96px]" /><span className="w-[128px] text-right num">{bytes(total)}</span><span className="w-[20px]" />
    </div>
  );
};

const Row: React.FC<{ w: Worktree; max: number }> = ({ w, max }) => {
  const findings = useStore((s) => s.findings);
  const toggle = useStore((s) => s.toggle);
  const remove = useStore((s) => s.remove);
  const item = pick(w, findings);
  const picked = useStore((s) => s.selection.has(item.key));
  const free = !item.locked && !item.busy;
  const st = STATE[w.state];
  return (
    <div
      {...itemProps(item, { path: w.path, folder: w.path })}
      onMouseEnter={() => useStore.getState().setHover(w.path)}
      onMouseLeave={() => useStore.getState().setHover(null)}
      onClick={() => free && toggle(item)}
      className={`tr group ${picked ? 'sel' : ''}`}
    >
      <Checkbox checked={picked} disabled={!free} onChange={() => toggle(item)} />
      <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
        <GitBranch size={13} strokeWidth={1.7} className="dim shrink-0" />
        <span className="truncate">{w.name}</span>
        {w.tool && <span className="dim text-[11px] shrink-0">{w.tool}</span>}
      </span>
      <Tip content={item.busy ?? w.note}>
        <span className="w-[190px] flex items-center gap-1.5 text-[12px] truncate" style={{ color: st.color }}>
          <st.icon size={12} strokeWidth={1.9} className="shrink-0" />
          <span className="truncate">{w.state === 'finished' ? st.label : w.note}</span>
        </span>
      </Tip>
      <span className="w-[96px] text-[12px] muted truncate">{age(w.last_used)}</span>
      <span className="w-[128px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (w.bytes / max) * 100)}%`, background: free ? 'var(--ok)' : 'var(--used)' }} /></span>
        <span className="w-[62px] text-right">{bytes(item.bytes)}</span>
      </span>
      <span className="w-[20px] flex justify-end">
        {free && (
          <Tip content="Remove this checkout">
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label="Remove" onClick={(e) => { e.stopPropagation(); remove([item]); }}><X size={12} /></button>
          </Tip>
        )}
      </span>
    </div>
  );
};
