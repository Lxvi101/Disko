import type React from 'react';
import { Bot, Brain, ChartPie, Cloud, FileStack, Gauge, GitBranch, LayoutGrid, Settings2, Waves, Sparkles, type LucideIcon } from 'lucide-react';
import { Overview } from '../../sections/Overview';
import { Timeline } from '../../sections/Timeline';
import { Worktrees } from '../../sections/Worktrees';
import { Space } from '../../sections/space/Space';
import { Clutter } from '../../sections/Clutter';
import { Apps } from '../../sections/Apps';
import { Agents } from '../../sections/Agents';
import { Memory } from '../../sections/Memory';
import { Settings } from '../../sections/Settings';

// Sections that may not exist yet in a checkout are picked up when their file appears.
const optional = import.meta.glob<Record<string, React.FC>>(['../../sections/LargeFiles.tsx', '../../sections/Cloud.tsx'], { eager: true });
const opt = (file: string, name: string): React.FC | undefined => optional[`../../sections/${file}`]?.[name];

export interface NavItem {
  id: string;
  label: string;
  /** The toolbar title, when it differs from the sidebar label. */
  title?: string;
  icon: LucideIcon;
  component?: React.FC;
}

/** Sidebar order = ⌘1…⌘9 order. Items whose section isn't built yet are left out. */
export const NAV: NavItem[] = ([
  { id: 'overview', label: 'Overview', icon: Gauge, component: Overview },
  { id: 'timeline', label: 'Timeline', icon: Waves, component: Timeline },
  { id: 'clutter', label: 'Clutter', icon: Sparkles, component: Clutter },
  { id: 'large', label: 'Large Files', icon: FileStack, component: opt('LargeFiles.tsx', 'LargeFiles') },
  { id: 'space', label: 'Disk Map', icon: ChartPie, component: Space },
  { id: 'apps', label: 'Apps', icon: LayoutGrid, component: Apps },
  { id: 'cloud', label: 'Cloud', icon: Cloud, component: opt('Cloud.tsx', 'Cloud') },
  { id: 'worktrees', label: 'Worktrees', icon: GitBranch, component: Worktrees },
  { id: 'agents', label: 'Agent Sessions', icon: Bot, component: Agents },
  { id: 'memory', label: 'Memory', icon: Brain, component: Memory },
] as NavItem[]).filter((n) => n.component);

export const SETTINGS: NavItem = { id: 'settings', label: 'Settings', icon: Settings2, component: Settings };

export const navItem = (id: string): NavItem | undefined => (id === 'settings' ? SETTINGS : NAV.find((n) => n.id === id));
