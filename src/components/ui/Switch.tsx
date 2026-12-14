import React from 'react';

/** A Mac switch, 32×18 (the small size used in settings rows). */
export const Switch: React.FC<{ on: boolean; onChange: (v: boolean) => void; color?: string; disabled?: boolean }> = ({ on, onChange, color = 'var(--accent)', disabled }) => (
  <button
    role="switch"
    aria-checked={on}
    disabled={disabled}
    onClick={(e) => { e.stopPropagation(); onChange(!on); }}
    className="relative w-[32px] h-[18px] rounded-full shrink-0 disabled:opacity-40"
    style={{ background: on ? color : 'var(--panel-3)', boxShadow: on ? undefined : 'inset 0 0 0 1px var(--line)', transition: 'background 150ms' }}
  >
    <span
      className="absolute top-[2px] w-[14px] h-[14px] rounded-full bg-white"
      style={{ left: on ? 16 : 2, boxShadow: '0 1px 2px rgba(0,0,0,.3)', transition: 'left 150ms ease' }}
    />
  </button>
);
