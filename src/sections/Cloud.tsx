// Cloud: what iCloud Drive, Google Drive, Dropbox, OneDrive & co. keep downloaded on this Mac, and
// offloading it. Offloading frees the local copy; the file stays in the cloud and downloads again
// when opened. Nothing is deleted. Photos is listed too, but only Photos can offload its originals.
import React, { useMemo, useState } from 'react';
import { ChevronRight, Cloud as CloudIcon, CloudDownload, ExternalLink, FileText, Folder, Loader2 } from 'lucide-react';
import { useStore } from '../store';
import { api } from '../lib/api';
import { age, bytes, count } from '../lib/format';
import { Icon } from '../lib/icons';
import { Checkbox } from '../components/ui/Checkbox';
import { Tip } from '../components/ui/Tip';
import { ToolbarItems, ToolbarSub } from '../components/shell/Toolbar';
import type { CloudItem, CloudPlace } from '../lib/types';

const APP_ICON: Record<string, string> = {
  photos: 'app:/System/Applications/Photos.app',
  'google-drive': 'app:/Applications/Google Drive.app',
  dropbox: 'app:/Applications/Dropbox.app',
  onedrive: 'app:/Applications/OneDrive.app',
  box: 'app:/Applications/Box.app',
};
const BLUE = '#6e9fd6';

export const Cloud: React.FC = () => {
  const places = useStore((s) => s.cloud);
  const offload = useStore((s) => s.offload);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const local = (places ?? []).filter((p) => p.can_offload).reduce((a, p) => a + p.local_bytes, 0);
  const cloudOnly = (places ?? []).reduce((a, p) => a + p.cloud_bytes, 0);
  const pickedBytes = useMemo(() => {
    let b = 0;
    for (const p of places ?? []) for (const it of p.items) if (picked.has(it.path)) b += it.local_bytes;
    return b;
  }, [places, picked]);
  const max = Math.max(1, ...(places ?? []).flatMap((p) => p.items.map((i) => i.local_bytes)));
  const flip = (paths: string[], on: boolean) => setPicked((s) => { const n = new Set(s); paths.forEach((p) => (on ? n.add(p) : n.delete(p))); return n; });

  return (
    <div className="h-full flex flex-col min-h-0">
      <ToolbarSub>{places ? `${bytes(local)} downloaded${cloudOnly ? ` · ${bytes(cloudOnly)} only in the cloud` : ''}` : 'Measuring…'}</ToolbarSub>
      <ToolbarItems>
        {picked.size > 0 && (
          <Tip content="They stay in the cloud and in Finder, and download again when you open them" side="bottom">
            <button className="btn btn-primary" onClick={() => { offload([...picked]); setPicked(new Set()); }}>
              <CloudDownload /> Offload <span className="num opacity-80">{bytes(pickedBytes)}</span>
            </button>
          </Tip>
        )}
      </ToolbarItems>

      {places && places.length === 0 ? (
        <div className="h-full flex flex-col items-center justify-center gap-2 pb-16 muted text-[13px]">
          <CloudIcon size={24} strokeWidth={1.5} />No iCloud Drive, cloud folders or Photos library on this Mac.
        </div>
      ) : (
        <>
          <div className="th">
            <span className="w-[14px]" />
            <span className="flex-1">Name</span>
            <span className="w-[110px]">Changed</span>
            <span className="w-[128px] text-right">On this Mac</span>
            <span className="w-[20px]" />
          </div>
          <div className="scroll flex-1 min-h-0 pb-6">
            {!places && Array.from({ length: 6 }, (_, i) => <div key={i} className="tr"><div className="h-3 rounded shimmer flex-1" style={{ opacity: 1 - i * 0.12 }} /></div>)}
            {places?.map((p) => (
              <Place key={p.id} p={p} open={!closed.has(p.id)} onToggle={() => setClosed((s) => { const n = new Set(s); if (n.has(p.id)) n.delete(p.id); else n.add(p.id); return n; })} picked={picked} flip={flip} max={max} />
            ))}
            <p className="px-5 pt-4 text-[11px] dim max-w-[620px]">Offloading keeps a file in the cloud and frees the copy on this Mac. It stays in Finder and downloads again when you open it. Nothing is deleted. Files that haven’t finished uploading stay.</p>
          </div>
        </>
      )}
    </div>
  );
};

const Place: React.FC<{ p: CloudPlace; open: boolean; onToggle: () => void; picked: Set<string>; flip: (paths: string[], on: boolean) => void; max: number }> = ({ p, open, onToggle, picked, flip, max }) => {
  const offload = useStore((s) => s.offload);
  const busy = useStore((s) => s.offloading.has(p.path));
  const icon = APP_ICON[p.provider];
  const n = p.items.filter((i) => picked.has(i.path)).length;
  return (
    <div className="zebra">
      <div className="tr grp group" onClick={onToggle}>
        <Checkbox checked={n > 0 && n === p.items.length} mixed={n > 0 && n < p.items.length} disabled={!p.items.length} onChange={(v) => flip(p.items.map((i) => i.path), v)} />
        <span className="flex-1 min-w-0 flex items-center gap-2">
          <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open && (p.items.length || p.note) ? 'rotate(90deg)' : undefined }} />
          {icon ? <Icon iconKey={icon} size={16} /> : <CloudIcon size={15} style={{ color: BLUE }} className="shrink-0" />}
          <span className="truncate">{p.title}</span>
          {p.account && <span className="muted font-normal text-[12px] truncate">{p.account}</span>}
          <span className="dim font-normal text-[11px] num shrink-0">
            {p.provider === 'photos' ? `${bytes(p.originals_bytes ?? 0)} originals` : `${count(p.local_files)} files${p.cloud_bytes ? ` · ${bytes(p.cloud_bytes)} only in the cloud` : ''}`}
          </span>
        </span>
        <span className="w-[110px] font-normal" onClick={(e) => e.stopPropagation()}>
          {p.can_offload ? (
            <Tip content={`Keep everything in ${p.title} only in the cloud`}>
              <button className="btn btn-sm" disabled={busy || p.local_bytes === 0} onClick={() => offload([p.path])}>
                {busy ? <Loader2 size={12} className="animate-spin" /> : <CloudDownload size={12} />} Offload All
              </button>
            </Tip>
          ) : p.provider === 'photos' ? (
            <button className="btn btn-sm" onClick={() => api.openPhotos()}><ExternalLink size={12} /> Open Photos</button>
          ) : null}
        </span>
        <span className="w-[128px] text-right num">{bytes(p.local_bytes)}</span>
        <span className="w-[20px]" />
      </div>
      {open && p.note && <div className="tr text-[12px] muted !h-auto py-1.5 pl-[64px]">{p.note}</div>}
      {open && p.items.map((it) => <ItemRow key={it.path} it={it} max={max} on={picked.has(it.path)} onPick={(v) => flip([it.path], v)} />)}
    </div>
  );
};

const ItemRow: React.FC<{ it: CloudItem; max: number; on: boolean; onPick: (v: boolean) => void }> = ({ it, max, on, onPick }) => {
  const offload = useStore((s) => s.offload);
  const busy = useStore((s) => s.offloading.has(it.path));
  return (
    <div className={`tr group ${on ? 'sel' : ''}`} onClick={() => onPick(!on)}
      onMouseEnter={() => useStore.getState().setHover(it.path)} onMouseLeave={() => useStore.getState().setHover(null)}>
      <Checkbox checked={on} onChange={onPick} />
      <span className="flex-1 min-w-0 flex items-center gap-2 pl-[20px]">
        {it.is_dir ? <Folder size={15} strokeWidth={1.7} className="muted shrink-0" /> : <FileText size={15} strokeWidth={1.7} className="muted shrink-0" />}
        <span className="truncate">{it.name}</span>
        {it.is_dir && <span className="dim text-[11px] num shrink-0">{count(it.local_files)} files</span>}
      </span>
      <span className="w-[110px] muted text-[12px] truncate">{it.modified ? age(it.modified) : ''}</span>
      <span className="w-[128px] flex items-center justify-end gap-2 num">
        <span className="sizebar"><i style={{ width: `${Math.max(3, (it.local_bytes / max) * 100)}%`, background: on ? 'var(--text)' : BLUE }} /></span>
        <span className="w-[62px] text-right">{bytes(it.local_bytes)}</span>
      </span>
      <span className="w-[20px] flex justify-end">
        <Tip content="Keep it only in the cloud">
          <button className="w-[18px] h-[18px] rounded-[4px] flex items-center justify-center opacity-0 group-hover:opacity-100 row-hover" aria-label={`Offload ${it.name}`} disabled={busy} onClick={(e) => { e.stopPropagation(); offload([it.path]); }}>
            {busy ? <Loader2 size={12} className="animate-spin" /> : <CloudDownload size={12} />}
          </button>
        </Tip>
      </span>
    </div>
  );
};
