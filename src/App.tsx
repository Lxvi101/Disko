import React, { useEffect } from 'react';
import { MotionConfig } from 'framer-motion';
import { useStore, type Section } from './store';
import { Sidebar } from './components/shell/Sidebar';
import { Toolbar, ToolbarProvider } from './components/shell/Toolbar';
import { StatusBar } from './components/shell/StatusBar';
import { Toasts } from './components/shell/Toasts';
import { UpdatePrompt } from './components/shell/UpdatePrompt';
import { DropDock } from './components/shell/DropDock';
import { ContextMenu } from './components/shell/ContextMenu';
import { NAV, navItem } from './components/shell/nav';
import { api } from './lib/api';

export const App: React.FC = () => {
  const section = useStore((s) => s.section) as string;
  const init = useStore((s) => s.init);
  useEffect(() => { init(); }, [init]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const st = useStore.getState();
      const typing = e.target instanceof HTMLElement && (e.target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName));
      if (e.key === 'Escape') { if (st.menu) st.closeMenu(); else st.clearSelection(); }
      // Space previews what the pointer is over, like Finder.
      if (e.key === ' ' && !typing && st.hover && st.hover.startsWith('/') && !st.hover.endsWith('/…')) {
        e.preventDefault();
        api.quicklook(st.hover);
      }
      // ⌘1…⌘9 follow the sidebar; ⌘, opens Settings.
      if (e.metaKey && /^[1-9]$/.test(e.key) && NAV[Number(e.key) - 1]) {
        e.preventDefault();
        st.go(NAV[Number(e.key) - 1].id as Section);
      }
      if (e.metaKey && e.key === ',') { e.preventDefault(); st.go('settings'); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  useEffect(() => {
    const it = navItem(section);
    document.title = it ? `${it.title ?? it.label} – Disko` : 'Disko';
  }, [section]);
  const current = navItem(section) ?? NAV[0];
  const Current = current.component!;
  return (
    <MotionConfig reducedMotion="user">
      <ToolbarProvider>
        <div className="app-bg h-full w-full flex">
          <Sidebar />
          <main className="content-bg flex-1 min-w-0 flex flex-col relative">
            <Toolbar title={current.title ?? current.label} />
            <div key={section} className="flex-1 min-h-0 relative">
              <Current />
            </div>
            <StatusBar />
            <DropDock />
            <Toasts />
          </main>
          <ContextMenu />
          <UpdatePrompt />
        </div>
      </ToolbarProvider>
    </MotionConfig>
  );
};
