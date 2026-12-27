import React from 'react';
import { Check, Trash2 } from 'lucide-react';
import { useStore, removableBytes, trashBytes, type Section } from '../../store';
import { bytes, count } from '../../lib/format';
import { api } from '../../lib/api';
import { Tip } from '../ui/Tip';
import { NAV, SETTINGS, type NavItem } from './nav';

/** Finder-style sidebar: sections with their counts, the disk, Settings at the bottom. */
export const Sidebar: React.FC = () => {
  const section = useStore((s) => s.section) as string;
  const go = useStore((s) => s.go);
  const clutter = useStore((s) => removableBytes(s.findings));
  const apps = useStore((s) => s.apps?.length);
  const agentBytes = useStore((s) => s.sessions?.reduce((a, t) => a + t.bytes, 0));
  const largeBytes = useStore((s) => s.large?.reduce((a, f) => a + f.bytes, 0));
  const cloudBytes = useStore((s) => s.cloud?.reduce((a, p) => a + p.local_bytes, 0));
  const trees = useStore((s) => s.worktrees?.length ?? (Object.values(s.findings).filter((f) => f.rule === 'agents.worktree').length || undefined));
  const counts: Record<string, string | undefined> = {
    clutter: clutter > 0 ? bytes(clutter) : undefined,
    apps: apps ? count(apps) : undefined,
    agents: agentBytes ? bytes(agentBytes) : undefined,
    large: largeBytes ? bytes(largeBytes) : undefined,
    worktrees: trees ? count(trees) : undefined,
    cloud: cloudBytes ? bytes(cloudBytes) : undefined,
  };
  const row = (it: NavItem) => (
    <button key={it.id} className={`side-row ${section === it.id ? 'on' : ''}`} onClick={() => go(it.id as Section)}>
      <it.icon strokeWidth={1.7} />
      <span className="truncate">{it.label}</span>
      {counts[it.id] && <span className="ct">{counts[it.id]}</span>}
    </button>
  );
  return (
    <nav className="sidebar drag-region relative z-20">
      {/* Room for the traffic lights; empty space drags the window. */}
      <div className="h-[52px] shrink-0" />
      <div className="flex flex-col gap-px">{NAV.map(row)}</div>
      <div className="side-hd">Macintosh HD</div>
      <Disk />
      <div className="flex-1" />
      {row(SETTINGS)}
    </nav>
  );
};

/** The disk at a glance: in use · clutter · free, and whether Disko is still looking. */
const Disk: React.FC = () => {
  const volume = useStore((s) => s.volume);
  const clutter = useStore((s) => removableBytes(s.findings));
  const p = useStore((s) => s.progress);
  const trash = useStore((s) => trashBytes(s.findings));
  const pickTrash = useStore((s) => s.pickTrash);
  const removing = useStore((s) => s.busyRemoving);
  const go = useStore((s) => s.go);
  const scanning = !!p && p.phase !== 'done' && p.phase !== 'none';
  if (!volume) return <div className="mx-2 h-[30px] rounded shimmer" />;
  const c = Math.min(clutter, volume.used);
  const hidden = volume.hidden.reduce((a, h) => a + h.bytes, 0);
  return (
    <div className="px-2 no-drag">
      <Tip
        content={
          <div className="flex flex-col gap-1 min-w-[180px]">
            <Legend color="var(--used)" label="In use" value={bytes(volume.used - c)} />
            <Legend color="var(--accent)" label="Clutter" value={bytes(c)} />
            <Legend color="var(--track)" label="Free" value={bytes(volume.free)} />
            {hidden > 0 && <div className="dim pt-1 max-w-[220px]">{bytes(hidden)} of “in use” is macOS, snapshots and space no folder shows.</div>}
          </div>
        }
        className="block"
      >
        <button className="block w-full mt-1" onClick={() => go('clutter')} aria-label="Disk usage">
          <div className="flex h-[4px] rounded-[2px] overflow-hidden gap-px">
            <span style={{ flex: volume.used - c, background: 'var(--used)' }} />
            <span style={{ flex: c, background: 'var(--accent)' }} />
            <span style={{ flex: volume.free, background: 'var(--track)' }} />
          </div>
        </button>
      </Tip>
      <div className="flex items-center gap-1.5 mt-[6px] text-[11px] dim num">
        <span className="truncate">{bytes(volume.free)} free of {bytes(volume.total)}</span>
        <span className="flex-1" />
        <Tip
          content={scanning
            ? <span><span className="num">{Math.round((p!.fraction ?? 0) * 100)}%</span> · {count(p!.files)} files<br /><span className="dim break-all">{p!.current.replace(/^\/Users\/[^/]+/, '~')}</span></span>
            : 'Up to date. Click to look again from scratch.'}
          side="top"
        >
          <button aria-label={scanning ? 'Scanning' : 'Scan again'} className="w-4 h-4 flex items-center justify-center" onClick={() => !scanning && api.rescan()}>
            {scanning ? <Ring fraction={p!.fraction ?? 0} /> : <Check size={11} strokeWidth={2.4} />}
          </button>
        </Tip>
      </div>
      {removing && (
        <div className="flex items-center gap-1.5 mt-[3px] text-[11px] num" style={{ color: 'var(--accent-text)' }} role="status">
          <span className="w-1.5 h-1.5 rounded-full" style={{ background: 'var(--accent-text)', animation: 'breathe 1.6s ease-in-out infinite' }} /> Deleting…
        </div>
      )}
      {trash > 0 && (
        <Tip content="Uses space until you empty it" side="top" className="block">
          <button className="flex items-center gap-1.5 mt-[3px] text-[11px] dim num" onClick={pickTrash}>
            <Trash2 size={11} /> {bytes(trash)} in Trash
          </button>
        </Tip>
      )}
    </div>
  );
};

const Ring: React.FC<{ fraction: number }> = ({ fraction }) => {
  const R = 5.5;
  const C = 2 * Math.PI * R;
  return (
    <svg width="14" height="14" viewBox="0 0 14 14">
      <circle cx="7" cy="7" r={R} fill="none" stroke="var(--track)" strokeWidth="1.6" />
      <circle cx="7" cy="7" r={R} fill="none" stroke="var(--accent-text)" strokeWidth="1.6" strokeLinecap="round" transform="rotate(-90 7 7)" strokeDasharray={C} strokeDashoffset={C * (1 - Math.max(0.05, fraction))} style={{ transition: 'stroke-dashoffset 400ms ease' }} />
    </svg>
  );
};

const Legend: React.FC<{ color: string; label: string; value: string }> = ({ color, label, value }) => (
  <div className="flex items-center gap-2">
    <span className="w-2 h-2 rounded-[2px]" style={{ background: color, boxShadow: 'inset 0 0 0 1px var(--line)' }} />
    <span className="flex-1">{label}</span>
    <span className="num font-semibold">{value}</span>
  </div>
);
