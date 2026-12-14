import React, { useEffect, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { ChevronRight } from 'lucide-react';
import { useStore, sel } from '../../store';
import { age, splitBytes, count } from '../../lib/format';
import { NodeIcon } from '../../lib/icons';
import { catOf } from '../../lib/categories';
import { api } from '../../lib/api';
import { Checkbox } from '../../components/ui/Checkbox';
import { Tip } from '../../components/ui/Tip';
import type { TreeNode } from '../../lib/types';
import { distinctOther, type MapNode } from './model';
import { itemProps } from '../../lib/interact';

/** Left panel: the current folder's items, biggest first. Clicking a folder opens it. */
export const FolderList: React.FC<{ tree: MapNode }> = ({ tree }) => {
  const kids: MapNode[] = tree.children ?? [];
  const max = Math.max(1, ...kids.map((k) => k.bytes));
  const s = splitBytes(tree.bytes);
  return (
    <div className="flex flex-col min-h-0 h-full">
      <div className="th !px-3">
        <span className="flex-1 min-w-0 flex items-center gap-2 truncate" style={{ color: 'var(--text)' }}>
          <NodeIcon node={{ ...tree, kind: tree.path === '/' ? 'disk' : 'dir' }} size={14} />
          <span className="truncate font-semibold">{tree.name}</span>
          <span className="num">{count(tree.files)} files</span>
        </span>
        <span className="num font-semibold" style={{ color: 'var(--text)' }}>{s.value} {s.unit}</span>
      </div>
      {/* Keyed by folder: opening another folder swaps the list; removals inside one still animate out. */}
      <div key={tree.path} className="scroll flex-1 min-h-0 pb-16 zebra">
        <AnimatePresence initial={false}>
          {kids.map((k, i) => <Row key={k.from ?? k.path} node={k} max={max} index={i} compact />)}
        </AnimatePresence>
      </div>
    </div>
  );
};

export const Row: React.FC<{ node: MapNode; max: number; index: number; indent?: number; expandable?: boolean; compact?: boolean }> = ({ node, max, index, indent = 0, expandable, compact }) => {
  const openFolder = useStore((s) => s.openFolder);
  const toggle = useStore((s) => s.toggle);
  const setHover = useStore((s) => s.setHover);
  const hovered = useStore((s) => s.hover === node.path);
  const picked = useStore((s) => s.selection.has(`p:${node.path}`));
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const cat = catOf(node.clutter);
  const s = splitBytes(node.bytes);
  const pickable = node.kind === 'dir' || node.kind === 'file';
  const selectable = pickable && !node.protected;
  const color = cat?.color ?? (node.kind === 'hidden' ? '#7c7a92' : 'var(--muted)');

  // Hovering the map scrolls the matching row into view.
  useEffect(() => {
    if (hovered && ref.current && !ref.current.matches(':hover')) ref.current.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [hovered]);

  const click = () => {
    if (expandable && node.kind === 'dir') return setOpen((o) => !o);
    if (node.kind === 'dir') openFolder(node.path);
    else if (selectable) toggle(sel.node(node));
  };

  return (
    <motion.div layout="position" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, height: 0 }} transition={{ duration: 0.16, delay: Math.min(0.12, index * 0.01) }}>
      <Tip content={node.kind === 'hidden' ? node.why : node.error} className="block">
        <div
          ref={ref}
          onClick={click}
          onDoubleClick={() => expandable && node.kind === 'dir' && openFolder(node.path)}
          onMouseEnter={() => setHover(node.path)}
          onMouseLeave={() => setHover(null)}
          {...itemProps(pickable ? sel.node(node) : null, { folder: node.kind === 'dir' ? node.path : undefined })}
          className={`tr ${picked ? 'sel' : ''}`}
          style={{ paddingLeft: (compact ? 12 : 20) + indent * 18, paddingRight: compact ? 12 : 20, background: hovered && !picked ? 'var(--panel-2)' : undefined }}
        >
          {selectable ? <Checkbox checked={picked} onChange={() => toggle(sel.node(node))} /> : <span className="w-[14px] shrink-0" />}
          {expandable && (
            <ChevronRight size={12} className="dim shrink-0 transition-transform" style={{ transform: open ? 'rotate(90deg)' : undefined, opacity: node.kind === 'dir' ? 1 : 0 }} />
          )}
          <NodeIcon node={node} size={16} />
          <span className="flex-1 min-w-0 truncate">{node.name}</span>
          {expandable && <span className="muted text-[12px] w-[96px] shrink-0 truncate">{age(node.newest)}</span>}
          <span className="sizebar"><i style={{ width: `${Math.max(3, (node.bytes / max) * 100)}%`, background: picked ? 'var(--text)' : color, opacity: cat || picked ? 1 : 0.55 }} /></span>
          <span className="num text-right shrink-0 w-[62px]">{s.value} {s.unit}</span>
        </div>
      </Tip>
      {expandable && open && <Children path={node.path} indent={indent + 1} />}
    </motion.div>
  );
};

/** Lazily loads one level for the list view's tree-table. */
const Children: React.FC<{ path: string; indent: number }> = ({ path, indent }) => {
  const version = useStore((s) => s.treeVersion + s.scanTick);
  const gone = useStore((s) => s.gone);
  const [t, setT] = useState<TreeNode | null>(null);
  useEffect(() => { api.tree(path, 1).then((x) => setT(x && distinctOther(x))).catch(() => {}); }, [path, version]);
  if (!t) return <div className="tr"><div className="h-3 flex-1 rounded shimmer" /></div>;
  const kids = (t.children ?? []).filter((c) => !gone.has(c.path));
  const max = Math.max(1, ...kids.map((k) => k.bytes));
  return <>{kids.map((k, i) => <Row key={k.path} node={k} max={max} index={i} indent={indent} expandable />)}</>;
};

export const ListView: React.FC<{ tree: MapNode }> = ({ tree }) => {
  const kids: MapNode[] = tree.children ?? [];
  const max = Math.max(1, ...kids.map((k) => k.bytes));
  return (
    <div className="h-full flex flex-col min-h-0">
      <div className="th">
        <span className="w-[14px]" />
        <span className="flex-1">Name</span>
        <span className="w-[96px]">Last modified</span>
        <span className="w-[120px] text-right">Size</span>
      </div>
      <div key={tree.path} className="scroll flex-1 min-h-0 pb-16 zebra">
        <AnimatePresence initial={false}>
          {kids.map((k, i) => <Row key={k.from ?? k.path} node={k} max={max} index={i} expandable />)}
        </AnimatePresence>
      </div>
    </div>
  );
};
