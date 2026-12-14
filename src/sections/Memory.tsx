import React, { useState } from 'react';
import { Bot, Check, Clock, Play, Plus, User, X, Users } from 'lucide-react';
import { useStore } from '../store';
import { api } from '../lib/api';
import { CAT, catOf } from '../lib/categories';
import { age, bytes, count } from '../lib/format';
import { Glyph } from '../lib/icons';
import { Tip } from '../components/ui/Tip';
import { Switch } from '../components/ui/Switch';
import { Group, GroupEmpty, GroupRow } from '../components/ui/Group';
import { ToolbarSub } from '../components/shell/Toolbar';
import type { MemoryOp, Routine } from '../lib/types';

export { Switch };

const SOURCE = {
  user: { icon: User, label: 'You' },
  agent: { icon: Bot, label: 'An agent' },
  community: { icon: Users, label: 'The community' },
} as const;

const update = (op: MemoryOp) => api.memoryUpdate(op).then((m) => useStore.setState({ memory: m }));

/** What Disko remembers: routines, what to keep, rules it learned, and the agents that can use it. */
export const Memory: React.FC = () => {
  const memory = useStore((s) => s.memory);
  const home = useStore((s) => s.boot?.home ?? '');
  const tilde = (p: string) => (home ? p.replace(home, '~') : p);
  if (!memory) return <div className="p-5"><div className="h-40 rounded-[10px] shimmer" /></div>;
  const on = memory.routines.filter((r) => r.enabled).length;
  return (
    <div className="scroll h-full">
      <ToolbarSub>{count(on)} routines on · {count(memory.keep.length)} kept · {count(memory.rules.length)} rules</ToolbarSub>
      <div className="max-w-[680px] mx-auto px-5 py-5 flex flex-col gap-6">
        <Group title="Routines">
          {!memory.routines.length && <GroupEmpty>Turn on the clock next to any clutter group.</GroupEmpty>}
          {memory.routines.map((r) => <RoutineRow key={r.id} r={r} />)}
        </Group>

        <Group title="Always keep" extra={<AddKeep />}>
          {!memory.keep.length && <GroupEmpty>Disko never touches what you list here.</GroupEmpty>}
          {memory.keep.map((k) => (
            <GroupRow key={k.id} title={k.note ?? tilde(k.pattern).split('/').pop()} sub={tilde(k.pattern)}>
              <Source source={k.source} />
              <Remove onClick={() => update({ type: 'unkeep', id: k.id })} />
            </GroupRow>
          ))}
        </Group>

        <Group title="What Disko learned">
          {!memory.rules.length && <GroupEmpty>Agents and the community teach Disko new kinds of clutter.</GroupEmpty>}
          {memory.rules.map((r) => {
            const cat = catOf(r.category) ?? CAT.cache;
            return (
              <GroupRow key={r.id} icon={<Glyph name="x" icon={cat.icon} color={cat.color} size={22} />} title={<Tip content={r.why}>{r.title}</Tip>} sub={tilde(r.pattern)}>
                <Source source={r.source} />
                <Remove onClick={() => update({ type: 'remove-rule', id: r.id })} />
              </GroupRow>
            );
          })}
          <Community />
        </Group>

        <Connect />
      </div>
    </div>
  );
};

const Source: React.FC<{ source: keyof typeof SOURCE }> = ({ source }) => {
  const s = SOURCE[source];
  return <Tip content={`Added by ${s.label.toLowerCase()}`}><s.icon size={13} className="dim" /></Tip>;
};

const Remove: React.FC<{ onClick: () => void }> = ({ onClick }) => (
  <Tip content="Remove"><button className="btn btn-ghost btn-icon btn-sm opacity-0 group-hover:opacity-100" aria-label="Remove" onClick={onClick}><X /></button></Tip>
);

const RoutineRow: React.FC<{ r: Routine }> = ({ r }) => {
  const cat = catOf(r.select.categories?.[0]);
  const toast = useStore((s) => s.toast);
  const [running, setRunning] = useState(false);
  const run = async () => {
    setRunning(true);
    try {
      const res = await api.routineRun(r.id);
      toast({ kind: 'freed', title: res.freed ? `${bytes(res.freed)} freed` : 'Already clean' });
      useStore.getState().refreshMemory();
      useStore.getState().refreshClutter();
    } finally { setRunning(false); }
  };
  return (
    <GroupRow
      icon={<Glyph name="x" icon={cat?.icon ?? Clock} color={cat?.color ?? '#c8875c'} size={22} />}
      title={r.title}
      sub={<>Every {r.every_days === 1 ? 'day' : `${r.every_days} days`} · {r.last_run ? `${age(r.last_run)}${r.last_freed ? `, freed ${bytes(r.last_freed)}` : ''}` : 'not run yet'}</>}
    >
      <Remove onClick={() => update({ type: 'remove-routine', id: r.id })} />
      <Tip content="Run now"><button className="btn btn-ghost btn-icon btn-sm" disabled={running} aria-label="Run now" onClick={run}><Play /></button></Tip>
      <Switch on={r.enabled} onChange={(v) => update({ type: 'set-routine', routine: { ...r, enabled: v } })} />
    </GroupRow>
  );
};

const AddKeep: React.FC = () => {
  const [open, setOpen] = useState(false);
  const [v, setV] = useState('');
  const submit = () => { if (v.trim()) update({ type: 'keep', pattern: v.trim() }); setV(''); setOpen(false); };
  return open ? (
    <label className="field w-[220px]">
      <input
        autoFocus value={v} onChange={(e) => setV(e.target.value)} onBlur={() => !v && setOpen(false)}
        onKeyDown={(e) => { if (e.key === 'Enter') submit(); if (e.key === 'Escape') setOpen(false); }}
        placeholder="~/path/to/keep" className="select-text" spellCheck={false}
      />
    </label>
  ) : (
    <Tip content="Add a path"><button className="btn btn-ghost btn-icon btn-sm" aria-label="Add a path" onClick={() => setOpen(true)}><Plus /></button></Tip>
  );
};

const Community: React.FC = () => {
  const c = useStore((s) => s.memory?.community);
  if (!c) return null;
  return (
    <GroupRow icon={<Users size={16} className="dim mx-[3px]" />} title="Share rules anonymously" sub={`${count(c.rules)} rules from others in use`}>
      <Switch on={c.enabled} onChange={(v) => update({ type: 'community', enabled: v })} />
    </GroupRow>
  );
};

const CLIENTS = [
  { id: 'claude-code', icon: 'claude' },
  { id: 'codex', icon: 'codex' },
  { id: 'cursor', icon: 'cursor' },
];

/** Agents that can ask Disko what's taking space, clean (Trash only) and teach it rules. */
const Connect: React.FC = () => {
  const mcp = useStore((s) => s.mcp);
  const [busy, setBusy] = useState<string | null>(null);
  const connect = async (id: string) => {
    setBusy(id);
    try { useStore.setState({ mcp: await api.mcpInstall(id) }); } catch (e) { useStore.getState().toast({ kind: 'error', title: 'Couldn’t connect', sub: String(e) }); }
    setBusy(null);
  };
  return (
    <Group title="Agents">
      {CLIENTS.map((c) => {
        const st = mcp?.find((m) => m.id === c.id);
        return (
          <GroupRow key={c.id} icon={<Glyph name={c.icon} size={22} />} title={st?.name ?? c.id} className={st && !st.present ? 'opacity-50' : ''}>
            {st?.connected ? (
              <span className="inline-flex items-center gap-1 text-[12px]" style={{ color: 'var(--ok)' }}><Check size={12} strokeWidth={2.6} /> Connected</span>
            ) : st && !st.present ? (
              <span className="dim text-[12px]">Not installed</span>
            ) : (
              <button className="btn btn-sm" disabled={!st || busy === c.id} onClick={() => connect(c.id)}>{busy === c.id ? 'Connecting…' : 'Connect'}</button>
            )}
          </GroupRow>
        );
      })}
    </Group>
  );
};
