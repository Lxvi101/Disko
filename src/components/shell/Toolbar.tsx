import React, { createContext, useContext, useState } from 'react';
import { createPortal } from 'react-dom';

/** Where a section puts its toolbar controls (right) and its count line (next to the title). */
const Slots = createContext<{ right: HTMLElement | null; sub: HTMLElement | null; set: (k: 'right' | 'sub', el: HTMLElement | null) => void } | null>(null);

export const ToolbarProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [slots, setSlots] = useState<{ right: HTMLElement | null; sub: HTMLElement | null }>({ right: null, sub: null });
  const set = React.useCallback((k: 'right' | 'sub', el: HTMLElement | null) => setSlots((s) => (s[k] === el ? s : { ...s, [k]: el })), []);
  return <Slots.Provider value={{ ...slots, set }}>{children}</Slots.Provider>;
};

/**
 * The window's unified toolbar, 52 tall: the section title and its count on the left, the section's own
 * controls on the right. Empty space drags the window.
 */
export const Toolbar: React.FC<{ title: string }> = ({ title }) => {
  const ctx = useContext(Slots)!;
  // Stable refs: a new callback each render would reset the slots and loop.
  const set = ctx.set;
  const subRef = React.useCallback((el: HTMLElement | null) => set('sub', el), [set]);
  const rightRef = React.useCallback((el: HTMLElement | null) => set('right', el), [set]);
  return (
    <header className="toolbar drag-region">
      <h1>{title}</h1>
      <span className="sub" ref={subRef} />
      <div className="flex-1" />
      <div className="toolbar-right flex items-center gap-2" ref={rightRef} />
    </header>
  );
};

/** Controls for the right side of the toolbar. */
export const ToolbarItems: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const el = useContext(Slots)?.right;
  return el ? createPortal(children, el) : null;
};

/** The quiet count next to the title ("38.4 GB · 63 items"). */
export const ToolbarSub: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const el = useContext(Slots)?.sub;
  return el ? createPortal(children, el) : null;
};
