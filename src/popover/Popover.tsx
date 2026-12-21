import React, { useCallback, useEffect, useState } from 'react';
import { AppWindow, Check } from 'lucide-react';
import { api, on } from '../lib/api';
import { CATEGORIES, tint } from '../lib/categories';
import { bytes } from '../lib/format';
import type { Finding, VolumeInfo } from '../lib/types';

/**
 * The menu bar popover (window "popover", `index.html#popover`): free space, what Clean would
 * remove, the biggest kinds of it, and Clean. Everything else is one click away in the main window.
 */
export const Popover: React.FC = () => {
  const [volume, setVolume] = useState<VolumeInfo | null>(null);
  const [findings, setFindings] = useState<Record<string, Finding>>({});
  const [state, setState] = useState<{ kind: 'idle' } | { kind: 'cleaning' } | { kind: 'done'; freed: number; trashed: number }>({ kind: 'idle' });

  const refresh = useCallback(() => {
    api.boot().then((b) => setVolume(b.volume)).catch(() => {});
    api.clutter().then((fs) => setFindings(Object.fromEntries(fs.map((f) => [f.id, f])))).catch(() => {});
  }, []);

  useEffect(() => {
    refresh();
    const offs = [
      on('popover:shown', () => { setState((s) => (s.kind === 'cleaning' ? s : { kind: 'idle' })); refresh(); }),
      on('volume', setVolume),
      on('clutter:upsert', (fs) => setFindings((m) => { const n = { ...m }; for (const f of fs) n[f.id] = f; return n; })),
      on('clutter:remove', (ids) => setFindings((m) => { const n = { ...m }; for (const id of ids) delete n[id]; return n; })),
    ];
    return () => { offs.forEach((p) => p.then((off) => off())); };
  }, [refresh]);

  // What Clean removes: safe, not in use, never the Trash.
  const safe = Object.values(findings).filter((f) => f.safety === 'safe' && !f.busy && f.category !== 'trash');
  const ready = safe.reduce((a, f) => a + f.bytes, 0);
  const cats = CATEGORIES.map((c) => ({ c, bytes: safe.filter((f) => f.category === c.id).reduce((a, f) => a + f.bytes, 0) }))
    .filter((x) => x.bytes > 0)
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, 4);

  const clean = async () => {
    setState({ kind: 'cleaning' });
    try {
      const r = await api.cleanSafe();
      setState({ kind: 'done', freed: r.freed, trashed: r.trashed.reduce((a, t) => a + t.bytes, 0) });
      refresh();
    } catch {
      setState({ kind: 'idle' });
    }
  };

  return (
    <div className="popover h-full flex flex-col p-[14px] rounded-[12px] overflow-hidden">
      <div className="flex items-center gap-3">
        <Ring volume={volume} ready={ready} />
        <div className="min-w-0">
          <div className="num text-[24px] leading-none font-normal">
            {volume ? bytes(volume.free) : '—'} <span className="text-[13px] muted">free</span>
          </div>
          <div className="num text-[11px] dim mt-1">{ready > 0 ? `${bytes(ready)} can go` : volume ? 'Nothing to clean' : ''}</div>
        </div>
      </div>
      <div className="h-px my-[10px]" style={{ background: 'var(--line-2)' }} />
      <div className="flex-1 min-h-0 flex flex-col">
        {cats.length ? cats.map(({ c, bytes: b }) => (
          <button key={c.id} className="h-[30px] shrink-0 flex items-center gap-2.5 px-1.5 -mx-1.5 rounded-[6px] row-hover text-left" onClick={() => api.showMain()}>
            <span className="w-[22px] h-[22px] rounded-[6px] flex items-center justify-center shrink-0" style={{ background: tint(c.color, 16), color: c.color }}>
              <c.icon size={13} strokeWidth={1.9} />
            </span>
            <span className="flex-1 truncate">{c.label}</span>
            <span className="num muted">{bytes(b)}</span>
          </button>
        )) : (
          <div className="flex-1 flex flex-col items-center justify-center gap-1.5">
            <span className="w-8 h-8 rounded-full flex items-center justify-center" style={{ background: 'var(--accent-soft)', color: 'var(--accent-text)' }}><Check size={16} strokeWidth={2.4} /></span>
            <span className="font-semibold">Factory fresh</span>
          </div>
        )}
      </div>
      <div className="h-px my-[10px]" style={{ background: 'var(--line-2)' }} />
      <div className="flex gap-1.5">
        {state.kind === 'done' ? (
          <div className="btn flex-1 !bg-transparent" style={{ color: 'var(--ok)' }}><Check /> {state.freed ? `${bytes(state.freed)} freed` : state.trashed ? `${bytes(state.trashed)} in Trash` : 'Already clean'}</div>
        ) : (
          <button className="btn btn-primary flex-1" disabled={!ready || state.kind === 'cleaning'} onClick={clean}>
            {state.kind === 'cleaning' ? 'Cleaning…' : ready ? <>Clean <span className="num opacity-75">{bytes(ready)}</span></> : 'Clean'}
          </button>
        )}
        <button className="btn btn-icon" aria-label="Open Disko" title="Open Disko" onClick={() => api.showMain()}><AppWindow /></button>
      </div>
    </div>
  );
};

/** The disk as a small ring: in use, what can go (accent), free. */
const Ring: React.FC<{ volume: VolumeInfo | null; ready: number }> = ({ volume, ready }) => {
  const R = 18;
  const C = 2 * Math.PI * R;
  const total = volume?.total || 1;
  const can = Math.min(ready, volume?.used ?? 0);
  const used = (volume?.used ?? 0) - can;
  return (
    <svg width="44" height="44" viewBox="0 0 44 44" className="shrink-0">
      <circle cx="22" cy="22" r={R} fill="none" stroke="var(--track)" strokeWidth="5" />
      <circle cx="22" cy="22" r={R} fill="none" stroke="var(--muted)" strokeOpacity="0.55" strokeWidth="5" strokeDasharray={`${(used / total) * C} ${C}`} transform="rotate(-90 22 22)" />
      <circle cx="22" cy="22" r={R} fill="none" stroke="var(--accent)" strokeWidth="5" strokeDasharray={`${(can / total) * C} ${C}`} strokeDashoffset={-(used / total) * C} transform="rotate(-90 22 22)" />
    </svg>
  );
};
