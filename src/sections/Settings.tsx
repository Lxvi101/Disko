import React, { useEffect, useState } from 'react';
import { Check, Moon, RotateCw, ShieldCheck, Sun, SunMoon, Terminal } from 'lucide-react';
import { useStore, type Theme } from '../store';
import { api } from '../lib/api';
import { Group, GroupRow } from '../components/ui/Group';
import { Switch } from '../components/ui/Switch';
import { ToolbarSub } from '../components/shell/Toolbar';
import type { MenubarSettings } from '../lib/types';

const THEMES: { id: Theme; icon: typeof Sun; label: string }[] = [
  { id: 'system', icon: SunMoon, label: 'Auto' },
  { id: 'dark', icon: Moon, label: 'Dark' },
  { id: 'light', icon: Sun, label: 'Light' },
];

export const Settings: React.FC = () => {
  const theme = useStore((s) => s.theme);
  const setTheme = useStore((s) => s.setTheme);
  const boot = useStore((s) => s.boot);
  const [menubar, setMenubar] = useState<MenubarSettings | null>(null);
  const [cli, setCli] = useState<string | null>(null);
  const [cliErr, setCliErr] = useState<string | null>(null);
  useEffect(() => {
    api.menubarSettings().then(setMenubar).catch(() => {});
    api.cliInstalled().then(setCli).catch(() => {});
  }, []);
  const stay = (v: boolean) => { const next = { stay_running: v }; setMenubar(next); api.setMenubarSettings(next).catch(() => {}); };

  return (
    <div className="scroll h-full px-5 py-5">
      <ToolbarSub>Disko {boot?.version ?? ''}</ToolbarSub>
      <div className="flex flex-col gap-5 max-w-[620px] mx-auto text-[13px]">
        <Group title="General">
          <GroupRow title="Appearance">
            <div className="seg">
              {THEMES.map((t) => (
                <button key={t.id} className={theme === t.id ? 'on seg-on' : ''} onClick={() => setTheme(t.id)}><t.icon />{t.label}</button>
              ))}
            </div>
          </GroupRow>
          <GroupRow title="Full Disk Access" sub="Lets Disko see everything, including Mail, Messages and other apps’ data.">
            {boot?.full_disk_access
              ? <span className="flex items-center gap-1.5" style={{ color: 'var(--ok)' }}><ShieldCheck size={15} strokeWidth={1.8} /> On</span>
              : <button className="btn btn-primary" onClick={() => api.openFullDiskAccess()}>Open System Settings</button>}
          </GroupRow>
          <GroupRow title="Scan again" sub="Disko keeps up with changes by itself; this looks at everything from scratch.">
            <button className="btn" onClick={() => api.rescan()}><RotateCw /> Scan Again</button>
          </GroupRow>
        </Group>

        <Group title="Menu bar">
          <GroupRow title="Keep running in the menu bar" sub="Closing the window leaves Disko in the menu bar, watching your disk.">
            <Switch on={!!menubar?.stay_running} disabled={!menubar} onChange={stay} />
          </GroupRow>
        </Group>

        <Group title="Terminal">
          <GroupRow
            icon={<Terminal size={15} className="muted shrink-0" />}
            title={<>The <code>disko</code> command</>}
            sub={cli ? `Installed at ${cli}. Try disko, disko large, disko clutter or disko help.` : cliErr ?? 'Disk status, clutter, large files and cleaning from Terminal. Removals go to the Trash.'}
          >
            {cli
              ? <span className="flex items-center gap-1.5" style={{ color: 'var(--ok)' }}><Check size={15} /> Installed</span>
              : <button className="btn" onClick={() => api.installCli().then((l) => { setCli(l); setCliErr(null); }).catch((e) => setCliErr(String(e)))}>Install</button>}
          </GroupRow>
        </Group>
      </div>
    </div>
  );
};
