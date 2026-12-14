import React from 'react';

/**
 * A System Settings–style group: an 11 pt header, then rows in one quiet rounded well,
 * separated by hairlines. For settings and short lists, not for big tables.
 */
export const Group: React.FC<{ title?: string; extra?: React.ReactNode; children: React.ReactNode; className?: string }> = ({ title, extra, children, className }) => (
  <section className={className}>
    {(title || extra) && (
      <div className="flex items-center gap-2 px-2.5 pb-1.5 min-h-[24px]">
        <h2 className="text-[11px] font-semibold dim flex-1">{title}</h2>
        {extra}
      </div>
    )}
    <div className="rounded-[10px] overflow-hidden [&>*+*]:border-t [&>*+*]:border-[var(--line)]" style={{ background: 'var(--panel)', boxShadow: 'inset 0 0 0 1px var(--line)' }}>
      {children}
    </div>
  </section>
);

/** One row in a Group: optional icon, a title with an optional second line, controls on the right. */
export const GroupRow: React.FC<{ icon?: React.ReactNode; title: React.ReactNode; sub?: React.ReactNode; children?: React.ReactNode; className?: string; onClick?: () => void }> = ({ icon, title, sub, children, className, onClick }) => (
  <div className={`group flex items-center gap-2.5 px-3 min-h-[40px] py-1.5 ${className ?? ''}`} onClick={onClick}>
    {icon}
    <div className="flex-1 min-w-0">
      <div className="truncate">{title}</div>
      {sub && <div className="muted text-[11px] leading-[14px] truncate">{sub}</div>}
    </div>
    {children}
  </div>
);

/** A row with nothing in it yet. */
export const GroupEmpty: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div className="px-3 h-[40px] flex items-center muted text-[12px]">{children}</div>
);
