import React from 'react';
import { Check, Minus } from 'lucide-react';

/** A Mac checkbox: 14 pt rounded square. `mixed` shows a dash (some children selected). */
export const Checkbox: React.FC<{ checked: boolean; mixed?: boolean; onChange: (v: boolean) => void; color?: string; size?: number; disabled?: boolean; title?: string }> = ({ checked, mixed, onChange, color = 'var(--accent)', size = 14, disabled, title }) => {
  const s = Math.min(size, 16);
  const on = checked || mixed;
  return (
    <span
      role="checkbox"
      aria-checked={mixed ? 'mixed' : checked}
      aria-disabled={disabled}
      title={title}
      tabIndex={disabled ? -1 : 0}
      onClick={(e) => { e.stopPropagation(); if (!disabled) onChange(!checked); }}
      onKeyDown={(e) => { if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); if (!disabled) onChange(!checked); } }}
      className="inline-flex items-center justify-center shrink-0"
      style={{
        width: s, height: s, borderRadius: 4,
        background: on ? color : 'var(--panel-2)',
        boxShadow: on ? 'inset 0 1px 0 rgba(255,255,255,.18)' : 'inset 0 0 0 1px var(--line-2)',
        opacity: disabled ? 0.35 : 1,
        color: 'white',
      }}
    >
      {mixed ? <Minus size={s - 4} strokeWidth={3} /> : checked ? <Check size={s - 4} strokeWidth={3} /> : null}
    </span>
  );
};
