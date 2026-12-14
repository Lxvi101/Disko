import React, { useState } from 'react';
import { ChartPie, ChevronLeft, ChevronRight, HardDrive, Home, LayoutGrid, List, ShieldCheck, CircleDot, X } from 'lucide-react';
import { useStore, type SpaceView } from '../../store';
import { api } from '../../lib/api';
import { parentOf } from '../../lib/format';
import { Tip } from '../../components/ui/Tip';
import { ToolbarItems, ToolbarSub } from '../../components/shell/Toolbar';
import { useSpaceTree } from './model';
import { Sunburst } from './Sunburst';
import { Bubbles } from './Bubbles';
import { Blocks } from './Blocks';
import { FolderList, ListView } from './FolderList';

const VIEWS: { id: SpaceView; icon: typeof ChartPie; label: string }[] = [
  { id: 'sunburst', icon: ChartPie, label: 'Sunburst' },
  { id: 'bubbles', icon: CircleDot, label: 'Bubbles' },
  { id: 'blocks', icon: LayoutGrid, label: 'Blocks' },
  { id: 'list', icon: List, label: 'List' },
];

export const Space: React.FC = () => {
  const { tree, error, retry } = useSpaceTree();
  const view = useStore((s) => s.spaceView);
  const boot = useStore((s) => s.boot);
  const [accessDismissed, setAccessDismissed] = useState(() => { try { return localStorage.getItem('disko.fda-dismissed') === '1'; } catch { return false; } });
  return (
    <div className="flex flex-col h-full min-h-0">
      <ToolbarSub><Breadcrumb /></ToolbarSub>
      <ToolbarItems><ViewSwitch /></ToolbarItems>
      {boot && !boot.full_disk_access && !accessDismissed && <AccessCard onDismiss={() => { setAccessDismissed(true); try { localStorage.setItem('disko.fda-dismissed', '1'); } catch { /* private mode */ } }} />}
      <div className="flex-1 min-h-0 flex">
        {view !== 'list' && (
          <div className="w-[clamp(300px,30vw,380px)] shrink-0 min-h-0 overflow-hidden" style={{ borderRight: '1px solid var(--line)' }}>
            {tree ? <FolderList tree={tree} /> : error ? null : <Skeleton />}
          </div>
        )}
        <div className={`flex-1 min-w-0 min-h-0 relative ${view === 'sunburst' ? 'p-4' : view === 'list' ? '' : 'p-3'}`}>
          {tree ? (
            view === 'sunburst' ? <Sunburst tree={tree} />
            : view === 'bubbles' ? <Bubbles tree={tree} />
            : view === 'blocks' ? <Blocks tree={tree} />
            : <ListView tree={tree} />
          ) : error ? (
            <MapError error={error} retry={retry} />
          ) : view === 'list' ? (
            <Skeleton />
          ) : (
            <div className="w-full h-full flex items-center justify-center"><div className="w-[50%] aspect-square rounded-full shimmer" /></div>
          )}
        </div>
      </div>
    </div>
  );
};

/** The map couldn't load: say so and offer the two things that help, instead of shimmering forever. */
const MapError: React.FC<{ error: string; retry: () => void }> = ({ error, retry }) => {
  const scanning = useStore((s) => !!s.progress && s.progress.phase !== 'done' && s.progress.phase !== 'none');
  return (
    <div className="w-full h-full flex flex-col items-center justify-center text-center gap-3 px-8">
      <HardDrive size={28} strokeWidth={1.5} className="dim" />
      <div className="text-[15px] font-semibold">{scanning ? 'Still looking at your disk…' : 'The map didn’t load'}</div>
      <div className="muted text-[12px] max-w-[380px]">{scanning ? 'It shows up the moment the first folders are measured.' : error}</div>
      {!scanning && (
        <div className="flex gap-2 mt-1">
          <button className="btn" onClick={retry}>Try again</button>
          <button className="btn btn-primary" onClick={() => { api.rescan(); retry(); }}>Scan again</button>
        </div>
      )}
    </div>
  );
};

const Skeleton = () => (
  <div className="pt-8">
    {Array.from({ length: 10 }, (_, i) => <div key={i} className="tr"><div className="h-3 flex-1 rounded shimmer" style={{ opacity: 1 - i * 0.08 }} /></div>)}
  </div>
);

const Breadcrumb: React.FC = () => {
  const path = useStore((s) => s.spacePath);
  const openFolder = useStore((s) => s.openFolder);
  const home = useStore((s) => s.boot?.home);
  const parts = path === '/' ? [] : path.split('/').filter(Boolean);
  const crumbs = [{ name: 'Macintosh HD', path: '/' }, ...parts.map((p, i) => ({ name: p, path: '/' + parts.slice(0, i + 1).join('/') }))];
  const up = parentOf(path);
  return (
    <span className="no-drag inline-flex items-center gap-0.5 min-w-0 text-[12px] ml-1">
      <button className="w-5 h-5 rounded-[5px] flex items-center justify-center row-hover disabled:opacity-30" aria-label="Back" disabled={!up} onClick={() => up && openFolder(up)}><ChevronLeft size={14} /></button>
      {crumbs.map((c, i) => (
        <React.Fragment key={c.path}>
          {i > 0 && <ChevronRight size={11} className="shrink-0 opacity-60" />}
          <button
            onClick={() => openFolder(c.path)}
            className="inline-flex items-center gap-1 px-1 h-5 rounded-[5px] row-hover truncate max-w-[180px]"
            style={{ color: i === crumbs.length - 1 ? 'var(--text)' : undefined }}
          >
            {c.path === home && <Home size={11} />}
            {c.name}
          </button>
        </React.Fragment>
      ))}
      {path === '/' && home && (
        <button className="inline-flex items-center gap-1 px-1.5 h-5 rounded-[5px] row-hover ml-1" style={{ color: 'var(--accent-text)' }} onClick={() => openFolder(home)}><Home size={11} /> Home</button>
      )}
    </span>
  );
};

const ViewSwitch: React.FC = () => {
  const view = useStore((s) => s.spaceView);
  const setView = useStore((s) => s.setView);
  return (
    <div className="seg no-drag">
      {VIEWS.map((v) => (
        <Tip key={v.id} content={v.label} side="bottom">
          <button aria-label={v.label} onClick={() => setView(v.id)} className={view === v.id ? 'on seg-on' : ''}>
            <v.icon strokeWidth={1.7} />
          </button>
        </Tip>
      ))}
    </div>
  );
};

/** Inline, never blocking: one slim row under the toolbar. */
const AccessCard: React.FC<{ onDismiss: () => void }> = ({ onDismiss }) => {
  const [asked, setAsked] = useState(false);
  const refreshBoot = useStore((s) => s.refreshBoot);
  return (
    <div className="no-drag h-[36px] shrink-0 flex items-center gap-2 pl-5 pr-3 text-[12px]" style={{ background: 'var(--accent-soft)', borderBottom: '1px solid var(--line)' }}>
      <ShieldCheck size={14} style={{ color: 'var(--accent-text)' }} />
      <span className="flex-1 min-w-0 truncate">Some folders stay hidden until Disko has Full Disk Access.</span>
      {asked ? (
        <button className="btn btn-sm" onClick={() => refreshBoot()}>I Turned It On</button>
      ) : (
        <button className="btn btn-sm btn-primary" onClick={() => { setAsked(true); api.openFullDiskAccess(); }}>Open Settings</button>
      )}
      <Tip content="Hide. Settings still has it." side="bottom">
        <button className="btn btn-ghost btn-icon btn-sm" aria-label="Hide" onClick={onDismiss}><X /></button>
      </Tip>
    </div>
  );
};
