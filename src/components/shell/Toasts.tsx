import React from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { AlertCircle, Info, Sparkles, Trash2, Undo2 } from 'lucide-react';
import { useStore } from '../../store';

const ICON = { freed: [Sparkles, 'var(--ok)'], trash: [Trash2, 'var(--muted)'], info: [Info, 'var(--accent-text)'], error: [AlertCircle, 'var(--danger)'] } as const;

export const Toasts: React.FC = () => {
  const toasts = useStore((s) => s.toasts);
  const undo = useStore((s) => s.undo);
  const dismiss = useStore((s) => s.dismiss);
  const pickTrash = useStore((s) => s.pickTrash);
  const hasSelection = useStore((s) => s.selection.size > 0);
  return (
    <div className="absolute right-4 z-[60] flex flex-col items-end gap-2 pointer-events-none transition-all" style={{ bottom: hasSelection ? 56 : 16 }}>
      <AnimatePresence initial={false}>
        {toasts.map((t) => {
          const [I, color] = ICON[t.kind];
          return (
            <motion.div
              key={t.id}
              layout
              initial={{ opacity: 0, y: 12 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, x: 24 }}
              transition={{ type: 'spring', stiffness: 500, damping: 36 }}
              className="pointer-events-auto glass-strong rounded-[10px] flex items-center gap-2.5 pl-3 pr-2 py-2 min-w-[240px] max-w-[380px]"
              onClick={() => !t.undo && dismiss(t.id)}
            >
              <I size={16} style={{ color }} className="shrink-0" />
              <div className="flex-1 min-w-0">
                <div className="font-semibold num">{t.title}</div>
                {t.sub && <div className="muted text-[11px] leading-[14px] truncate">{t.sub}</div>}
              </div>
              {t.emptyTrash && <button className="btn btn-sm" onClick={() => { dismiss(t.id); pickTrash(); }}>Empty…</button>}
              {t.undo && (
                <button className="btn btn-sm" onClick={() => undo(t.id, t.undo!)}>
                  <Undo2 /> Undo
                </button>
              )}
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
};
