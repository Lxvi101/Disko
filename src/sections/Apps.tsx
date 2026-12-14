import React, { useMemo, useState } from 'react';
import { Apple, ChevronRight, ExternalLink, Gamepad2, LayoutGrid, RotateCcw, Search, X } from 'lucide-react';
import { useStore, sel, isGone } from '../store';
import { api } from '../lib/api';
import { age, bytes, count, daysSince } from '../lib/format';
import { Icon } from '../lib/icons';
import { Checkbox } from '../components/ui/Checkbox';
import { itemProps } from '../lib/interact';
import { Tip } from '../components/ui/Tip';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import { AppStorageView } from './AppStorage';
import type { AppInfo, Game } from '../lib/types';

type Sort = 'size' | 'used' | 'name';
const IDLE_DAYS = 90;

export const Apps: React.FC = () => {
  const apps = useStore((s) => s.apps);
  const games = useStore((s) => s.games);
  const gone = useStore((s) => s.gone);
  const [sort, setSort] = useState<{ key: Sort; desc: boolean }>({ key: 'size', desc: true });
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState<AppInfo | null>(null);
  const [gamesOpen, setGamesOpen] = useState(true);

  const q = query.trim().toLowerCase();
  const sorted = useMemo(() => {
    const dir = sort.desc ? -1 : 1;
    return (apps ?? [])
      .filter((a) => !q || a.name.toLowerCase().includes(q) || a.bundle_id.toLowerCase().includes(q))
      .sort((a, b) => sort.key === 'name' ? dir * a.name.localeCompare(b.name) : sort.key === 'used' ? dir * ((a.last_used ?? 0) - (b.last_used ?? 0)) : dir * (a.app_bytes + a.data_bytes - (b.app_bytes + b.data_bytes)));
  }, [apps, sort, q]);
  const gameList = useMemo(() => (games ?? []).filter((g) => !isGone(gone, g.path) && (!q || g.name.toLowerCase().includes(q))), [games, gone, q]);
  const total = (apps ?? []).reduce((a, x) => a + x.app_bytes + x.data_bytes, 0);
  const max = Math.max(1, ...sorted.map((a) => a.app_bytes + a.data_bytes), ...gameList.map((g) => g.bytes));
  const idle = (apps ?? []).filter((a) => !a.apple && daysSince(a.last_used) > IDLE_DAYS).length;
  const head = (key: Sort, label: string, cls: string) => (
    <span className={cls}>
      <button className={sort.key === key ? 'on' : ''} onClick={() => setSort((s) => ({ key, desc: s.key === key ? !s.desc : key !== 'name' }))}>
        {label}{sort.key === key && <span className="text-[9px]">{sort.desc ? '▼' : '▲'}</span>}
      </button>
    </span>
  );

  if (open) return <AppStorageView app={apps?.find((a) => a.path === open.path) ?? open} onBack={() => setOpen(null)} />;

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>
        {apps ? <>{bytes(total)} · {count(apps.length)} apps{idle > 0 && <span className="ml-2">{idle} unused for 3 months</span>}</> : 'Measuring your apps…'}
      </ToolbarSub>
      <ToolbarItems>
        <label className="field w-[180px]">
          <Search />
          <input id="apps-search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search" spellCheck={false} />
          {query && <button aria-label="Clear" onClick={() => setQuery('')}><X size={12} className="dim" /></button>}
        </label>
      </ToolbarItems>

      <div className="th">
        <span className="w-[14px]" />
        {head('name', 'Name', 'flex-1 min-w-0')}
        {head('used', 'Last used', 'w-[110px]')}
        {head('size', 'Size', 'w-[128px] flex justify-end')}
        <span className="w-[64px]" />
      </div>
      <div className="scroll flex-1 min-h-0 pb-6">
        {gameList.length > 0 && (
          <div className="zebra">
            <div className="tr grp" onClick={() => setGamesOpen((v) => !v)}>
              <span className="w-[14px]" />
              <span className="flex-1 min-w-0 flex items-center gap-2">
                <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: gamesOpen ? 'rotate(90deg)' : undefined }} />
                <Gamepad2 size={15} strokeWidth={1.7} className="muted" />
                <Tip content="Steam games uninstall in Steam, so its library stays in sync. CrossOver bottles go to the Trash."><span>Games &amp; Windows apps</span></Tip>
                <span className="dim font-normal text-[11px] num">{gameList.length}</span>
              </span>
              <span className="w-[110px]" />
              <span className="w-[128px] text-right num">{bytes(gameList.reduce((a, g) => a + g.bytes, 0))}</span>
              <span className="w-[64px]" />
            </div>
            {gamesOpen && gameList.map((g) => <GameRow key={g.id} g={g} max={max} />)}
          </div>
        )}
        <div className="zebra">
          {gameList.length > 0 && (
            <div className="tr grp">
              <span className="w-[14px]" />
              <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]"><LayoutGrid size={15} strokeWidth={1.7} className="muted" />Apps<span className="dim font-normal text-[11px] num">{sorted.length}</span></span>
              <span className="w-[110px]" /><span className="w-[128px] text-right num">{bytes(total)}</span><span className="w-[64px]" />
            </div>
          )}
          {!apps && Array.from({ length: 12 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.07 }} /></div>)}
          {sorted.map((a) => <AppRow key={a.path} app={a} max={max} onOpen={a.storage ? () => setOpen(a) : undefined} />)}
        </div>
      </div>
    </div>
  );
};

const AppRow: React.FC<{ app: AppInfo; max: number; onOpen?: () => void }> = ({ app, max, onOpen }) => {
  const picked = useStore((s) => s.selection.has(`a:${app.path}`));
  const toggle = useStore((s) => s.toggle);
  const remove = useStore((s) => s.remove);
  const item = sel.app(app);
  const locked = app.running || app.apple;
  const stale = !app.apple && daysSince(app.last_used) > IDLE_DAYS;
  const home = useStore((s) => s.boot?.home);
  // Reset: move chosen data in ~/Library to the Trash while the app stays installed.
  const [reset, setReset] = useState<Set<string> | null>(null);
  const [resetting, setResetting] = useState(false);
  const owned = home ? app.data_paths.filter((p) => p.startsWith(`${home}/Library/`) && !p.startsWith(`${home}/Library/LaunchAgents/`)) : [];
  const canReset = !app.apple && !app.uninstaller && !app.bundle_id.toLowerCase().startsWith('com.adobe.') && owned.length > 0;
  const chosen = owned.filter((p) => reset?.has(p));
  const resetData = async () => {
    setResetting(true);
    try {
      const result = await api.resetApp(app.path, chosen);
      const store = useStore.getState();
      if (result.trashed.length) {
        store.toast({ kind: 'trash', title: `${app.name} data moved to Trash`, undo: result.trashed });
        await store.refreshApps();
      }
      const issue = result.failed[0] ?? result.skipped[0];
      if (issue) store.toast({ kind: 'info', title: 'Some app data stayed', sub: issue.error });
      setReset(null);
    } catch (error) {
      useStore.getState().toast({ kind: 'error', title: 'Couldn’t reset app data', sub: String(error) });
    } finally {
      setResetting(false);
    }
  };
  return (
    <>
    {/* A row with a storage page opens it (chevron); the checkbox selects. */}
    <div
      {...itemProps(item)}
      className={`tr group ${picked ? 'sel' : ''}`}
      style={{ cursor: onOpen ? 'pointer' : undefined }}
      onClick={() => (onOpen ? onOpen() : !locked && toggle(item))}
    >
      <Checkbox checked={picked} disabled={locked} onChange={() => toggle(item)} title={app.running ? `${app.name} is open` : app.apple ? 'Part of macOS' : undefined} />
      <span className="flex-1 min-w-0 flex items-center gap-2">
        <span className="relative shrink-0">
          <Icon iconKey={app.icon} size={18} />
          {app.running && <span className="absolute -bottom-0.5 -right-0.5 w-2 h-2 rounded-full" style={{ background: 'var(--ok)', boxShadow: '0 0 0 1.5px var(--bg)' }} />}
        </span>
        <span className="truncate">{app.name}</span>
        {app.apple && <Apple size={12} className="dim shrink-0" />}
        {app.version && <span className="dim text-[11px] truncate">{app.version}</span>}
      </span>
      <span className="w-[110px] text-[12px] truncate" style={{ color: stale ? 'var(--warn)' : 'var(--muted)' }}>{app.running ? 'Open now' : app.last_used ? age(app.last_used) : 'Never opened'}</span>
      <Tip content={<span><b>{bytes(app.app_bytes)}</b> app · <b>{bytes(app.data_bytes)}</b> its data</span>}>
        <span className="w-[128px] flex items-center justify-end gap-2 num">
          <span className="sizebar">
            <i style={{ width: `${Math.max(3, (app.app_bytes / max) * 100)}%`, background: picked ? 'var(--text)' : 'var(--accent)' }} />
            <i style={{ left: `${(app.app_bytes / max) * 100}%`, width: `${(app.data_bytes / max) * 100}%`, background: 'color-mix(in srgb, var(--accent-text) 45%, transparent)' }} />
          </span>
          <span className="w-[62px] text-right">{bytes(app.app_bytes + app.data_bytes)}</span>
        </span>
      </Tip>
      <span className="w-[64px] flex justify-end gap-1">
        {!locked && (
          <Tip content={`Move ${app.name} and its data to the Trash`}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label={`Uninstall ${app.name}`} onClick={(e) => { e.stopPropagation(); remove([item]); }}>
              <X size={12} />
            </button>
          </Tip>
        )}
        {canReset && (
          <Tip content={`Reset ${app.name}: choose data to move to the Trash, the app stays`}>
            <button className={`w-[18px] h-[18px] rounded-[4px] flex items-center justify-center row-hover ${reset ? '' : 'opacity-0 group-hover:opacity-100'}`} style={{ color: reset ? 'var(--accent-text)' : undefined }} aria-label={`Review data to reset for ${app.name}`} aria-expanded={reset !== null} onClick={(e) => { e.stopPropagation(); setReset(reset === null ? new Set() : null); }}>
              <RotateCcw size={12} />
            </button>
          </Tip>
        )}
        {onOpen && (
          <Tip content={`Everything ${app.name} keeps, item by item`}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center row-hover" aria-label={`Manage ${app.name}`} onClick={(e) => { e.stopPropagation(); onOpen(); }}>
              <ChevronRight size={13} />
            </button>
          </Tip>
        )}
      </span>
    </div>
    {canReset && reset !== null && (
      <>
        {owned.map((p) => (
          <div key={p} className={`tr ${reset.has(p) ? 'sel' : ''}`} onClick={() => { if (resetting) return; const next = new Set(reset); if (next.has(p)) next.delete(p); else next.add(p); setReset(next); }}>
            <span className="w-[14px]" />
            <span className="flex-1 min-w-0 flex items-center gap-2 pl-[26px]">
              <Checkbox checked={reset.has(p)} disabled={resetting} onChange={() => { const next = new Set(reset); if (next.has(p)) next.delete(p); else next.add(p); setReset(next); }} />
              <span className="truncate text-[12px]" title={p}>{p.replace(home!, '~')}</span>
            </span>
          </div>
        ))}
        <div className="tr">
          <span className="w-[14px]" />
          <span className="flex-1 min-w-0 flex items-center gap-2 pl-[26px]">
            <button className="btn btn-sm" disabled={!chosen.length || app.running || resetting} onClick={resetData}>
              {app.running ? `Quit ${app.name} to Reset` : 'Move to Trash'}
            </button>
            <span className="dim text-[11px] truncate">{app.name} stays installed.</span>
          </span>
        </div>
      </>
    )}
    </>
  );
};

// Steam games and CrossOver bottles: removed the launcher's way so its library stays in sync.
// Steam opens its own uninstall dialog; a bottle goes to the Trash (Undo).
const GameRow: React.FC<{ g: Game; max: number }> = ({ g, max }) => {
  const remove = useStore((s) => s.remove);
  const toggle = useStore((s) => s.toggle);
  const item = sel.game(g);
  const canPick = !item.busy;
  const picked = useStore((s) => s.selection.has(item.key));
  const stale = daysSince(g.last_used) > IDLE_DAYS;
  return (
    <div {...itemProps(canPick ? item : null)} className={`tr group ${picked ? 'sel' : ''}`} onClick={() => canPick && toggle(item)}>
      <Checkbox checked={picked} disabled={!canPick} onChange={() => toggle(item)} title={item.busy} />
      <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
        <Icon iconKey={g.icon} size={18} />
        <span className="truncate">{g.name}</span>
        <span className="dim text-[11px] shrink-0">{g.launcher_name}</span>
      </span>
      <span className="w-[110px] text-[12px] truncate" style={{ color: stale ? 'var(--warn)' : 'var(--muted)' }}>{g.running ? 'Playing now' : g.last_used ? age(g.last_used) : 'Never played'}</span>
      <span className="w-[128px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (g.bytes / max) * 100)}%`, background: 'var(--accent)' }} /></span>
        <span className="w-[62px] text-right">{bytes(g.bytes)}</span>
      </span>
      <span className="w-[64px] flex justify-end">
        {g.uninstall_url ? (
          <Tip content={`Uninstall in ${g.launcher_name}: it asks first and keeps its library in sync`}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label={`Uninstall ${g.name} in ${g.launcher_name}`} onClick={(e) => { e.stopPropagation(); api.launcherUninstall(g.id); }}>
              <ExternalLink size={12} />
            </button>
          </Tip>
        ) : !g.running && (
          <Tip content={`Move the ${g.name} bottle to the Trash`}>
            <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label={`Remove ${g.name}`} onClick={(e) => { e.stopPropagation(); remove([item]); }}>
              <X size={12} />
            </button>
          </Tip>
        )}
      </span>
    </div>
  );
};
