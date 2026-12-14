import React from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Trash2, X } from 'lucide-react';
import { useStore } from '../../store';
import { bytes, count } from '../../lib/format';
import { HoldButton } from '../ui/HoldButton';
import { Tip } from '../ui/Tip';

/**
 * The window's status bar, there only while something is selected: what's selected, and the one action.
 * No confirmation: Undo lives in the toast; emptying the Trash is press-and-hold.
 */
export const StatusBar: React.FC = () => {
  const selection = useStore((s) => s.selection);
  const clear = useStore((s) => s.clearSelection);
  const remove = useStore((s) => s.remove);
  const keep = useStore((s) => s.keep);
  const items = [...selection.values()];
  const total = items.reduce((a, i) => a + i.bytes, 0);
  const permanent = items.some((i) => i.permanent);
  // Permanent sessions (Codex threads deleted the Codex way) vs emptying the Trash.
  const sessions = items.filter((i) => i.permanent).every((i) => i.kind === 'session');
  const allTrash = items.every((i) => i.trash);
  return (
    <AnimatePresence initial={false}>
      {items.length > 0 && (
        <motion.div initial={{ height: 0 }} animate={{ height: 44 }} exit={{ height: 0 }} transition={{ duration: 0.16, ease: 'easeOut' }} className="overflow-hidden shrink-0">
          <div className="statusbar">
            <span className="num muted">
              <b className="font-semibold" style={{ color: 'var(--text)' }}>{bytes(total)}</b> selected · {count(items.length)} {items.length === 1 ? 'item' : 'items'}
            </span>
            <Tip content="Clear selection"><button className="btn btn-ghost btn-icon btn-sm" aria-label="Clear selection" onClick={clear}><X /></button></Tip>
            <div className="flex-1" />
            {!items.some((i) => i.locked) && <button className="btn" onClick={() => keep(items)}>Always Keep</button>}
            {permanent ? (
              <HoldButton onDone={() => remove(items)}><Trash2 /> {sessions ? 'Hold to Delete' : 'Hold to Empty'}</HoldButton>
            ) : (
              <button className="btn btn-primary" onClick={() => remove(items)}>{allTrash ? 'Move to Trash' : 'Remove'}</button>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
};
