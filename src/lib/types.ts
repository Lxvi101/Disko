// Mirrors src-tauri/crates/core/src/types.rs (snake_case on purpose) and docs/contract.md.

export type Category =
  | 'build' | 'cache' | 'packages' | 'developer' | 'leftovers' | 'old-versions' | 'installers'
  | 'logs' | 'agent-data' | 'containers' | 'extras' | 'forgotten' | 'trash' | 'temp';

export type Safety = 'safe' | 'review';
export type Source = 'builtin' | 'user' | 'agent' | 'community';

export type Action =
  | { type: 'inspect' }
  | { type: 'evict' }
  | { type: 'trash-similar'; reference: string }
  | { type: 'clear-downloads' }
  | { type: 'delete' }
  | { type: 'trash' }
  | { type: 'command'; argv: string[]; label: string };

export interface Finding {
  id: string;
  rule: string;
  category: Category;
  title: string;
  detail?: string;
  icon: string;
  paths: string[];
  /** What removing it gives back. */
  bytes: number;
  /** Shows in Finder too, but copies elsewhere share it (APFS clones, hard links): it wouldn't come back. */
  shared?: number;
  last_used?: number;
  safety: Safety;
  action: Action;
  regrows: boolean;
  why: string;
  busy?: string;
  admin?: boolean;
  source?: Source;
}

export interface TreeNode {
  name: string;
  path: string;
  /** "dir" | "file" | "other" */
  kind: string;
  bytes: number;
  files: number;
  newest?: number;
  clutter?: Category;
  error?: string;
  children?: TreeNode[];
  /** The protected-path guard refuses to remove it; don't offer to. */
  protected?: boolean;
}

export interface HiddenSpace {
  /** "snapshots" | "system" | "vm" | "unreadable" | "purgeable" | "held" | "other" */
  kind: string;
  label: string;
  bytes: number;
  why: string;
}

export interface VolumeInfo {
  name: string;
  total: number;
  used: number;
  free: number;
  purgeable: number;
  scanned: number;
  hidden: HiddenSpace[];
}

export interface ScanProgress {
  /** "probes" | "walk" | "done" */
  phase: string;
  files: number;
  dirs: number;
  bytes: number;
  elapsed_ms: number;
  current: string;
  fraction: number;
}

export interface Trashed { from: string; to: string; bytes: number }
export interface CleanFailure { path: string; error: string }

export interface CleanResult {
  /** Bytes the disk really got back. */
  freed: number;
  /** Removed, but still in use by copies elsewhere. */
  shared?: number;
  removed: string[];
  trashed: Trashed[];
  failed: CleanFailure[];
  skipped: CleanFailure[];
  notes?: string[];
}

export interface BootInfo {
  version: string;
  home: string;
  full_disk_access: boolean;
  volume: VolumeInfo;
  snapshot_age_s: number | null;
}

export interface AppInfo {
  name: string;
  bundle_id: string;
  path: string;
  version?: string;
  icon: string;
  app_bytes: number;
  data_bytes: number;
  data_paths: string[];
  uninstaller?: string;
  last_used?: number;
  running: boolean;
  apple: boolean;
  /** Disko has a storage page for it (`app_storage`): Xcode, Adobe, browsers, Electron apps. */
  storage?: boolean;
}

/** One app's storage page: everything it keeps that you can sort out item by item. */
export interface AppStorage {
  app: { name: string; path: string; icon: string; version?: string; profile: 'xcode' | 'adobe' | 'browser' | 'electron' | string };
  bytes: number;
  groups: StorageGroup[];
}

export interface StorageGroup {
  /** "simulators" | "runtimes" | "device-support" | "derived-data" | "archives" | "caches" | "xcodes" | "media-cache" | "old-versions" | "profiles" | "cli-versions" */
  id: string;
  title: string;
  /** Glyph key. */
  icon: string;
  bytes: number;
  /** Fine print for the whole group, only where it matters. */
  note?: string;
  /** Findings: removed through `clean` by id like any other. */
  items: Finding[];
}

export interface AgentSession {
  id: string;
  title?: string;
  bytes: number;
  started?: number;
  last_used?: number;
  paths: string[];
  /** "session" | "worktree" | "scratch" */
  kind: string;
  /** In use right now ("Running in Codex"): can't be removed. */
  busy?: string;
  /** Worth knowing before removing ("2 commits not pushed"). */
  warning?: string;
  /** The tool deletes it itself ("Deleted in Codex"): permanent, keeps the tool's database right. */
  native?: string;
  /** Of `bytes`, what sits in the tool's shared database. */
  db_bytes?: number;
  /** Nothing needs it any more, and why. */
  left_behind?: string;
}

export interface AgentProject {
  name: string;
  path?: string;
  bytes: number;
  last_used?: number;
  sessions: AgentSession[];
  /** The project folder no longer exists. */
  missing?: boolean;
}

/** Something a tool keeps for all its sessions (database, logs, packages). `paths` empty: kept. */
export interface AgentShared { label: string; bytes: number; paths: string[]; why: string }

export interface AgentTool {
  tool: string;
  name: string;
  icon: string;
  bytes: number;
  projects: AgentProject[];
  roots?: string[];
  /** What removing sessions can give back. */
  session_bytes?: number;
  shared?: AgentShared[];
}

export interface KeepEntry { id: string; pattern: string; note?: string; source: 'user' | 'agent'; added: number }

export interface LearnedRule {
  id: string;
  pattern: string;
  category: Category;
  title: string;
  why: string;
  regrows: boolean;
  safety: Safety;
  source: 'user' | 'agent' | 'community';
  added: number;
  shared: boolean;
}

export interface Routine {
  id: string;
  title: string;
  select: { categories?: Category[]; rules?: string[] };
  every_days: number;
  min_age_days: number;
  enabled: boolean;
  last_run?: number;
  last_freed?: number;
}

export interface Memory {
  keep: KeepEntry[];
  rules: LearnedRule[];
  routines: Routine[];
  community: { enabled: boolean; rules: number; updated?: number };
}

export type MemoryOp =
  | { type: 'keep'; pattern: string; note?: string }
  | { type: 'unkeep'; id: string }
  | { type: 'add-rule'; rule: LearnedRule }
  | { type: 'remove-rule'; id: string }
  | { type: 'set-routine'; routine: Routine }
  | { type: 'remove-routine'; id: string }
  | { type: 'community'; enabled: boolean };

/** Added by the frontend (not yet in docs/contract.md): MCP clients Disko can register itself with. */
export interface McpClient {
  id: string;
  name: string;
  /** The client is installed on this Mac. */
  present: boolean;
  /** Disko's MCP server is registered in it. */
  connected: boolean;
}

export interface Events {
  'scan:progress': ScanProgress;
  'scan:tree': TreeNode;
  'clutter:upsert': Finding[];
  'clutter:remove': string[];
  'tree:changed': { paths: string[] };
  volume: VolumeInfo;
  memory: Memory;
  /** A scan finished: `changes` and `worktrees` have something new to say. */
  changes: null;
  /** The menu bar popover just opened: refresh what it shows. */
  'popover:shown': null;
}

/** One of your biggest files (`large_files`). */
export interface LargeFile {
  path: string;
  name: string;
  bytes: number;
  modified?: number;
  /** Last opened, when newer than modified. */
  opened?: number;
  kind: 'video' | 'audio' | 'image' | 'disk-image' | 'archive' | 'installer' | 'model' | 'document' | 'other';
  /** In iCloud Drive or a cloud folder: can be offloaded instead of removed. */
  cloud: boolean;
  protected: boolean;
}

/** iCloud Drive, a CloudStorage provider (Google Drive, Dropbox, OneDrive, Box …) or the Photos library. */
export interface CloudPlace {
  id: string;
  provider: 'icloud' | 'photos' | 'google-drive' | 'dropbox' | 'onedrive' | 'box' | 'cloud' | string;
  title: string;
  account?: string;
  path: string;
  local_bytes: number;
  cloud_bytes: number;
  local_files: number;
  can_offload: boolean;
  note?: string;
  originals_bytes?: number;
  items: CloudItem[];
}

export interface CloudItem {
  path: string;
  name: string;
  is_dir: boolean;
  local_bytes: number;
  local_files: number;
  modified?: number;
}

/** A Steam game or CrossOver bottle. */
export interface Game {
  id: string;
  launcher: 'steam' | 'crossover' | string;
  launcher_name: string;
  name: string;
  path: string;
  bytes: number;
  last_used?: number;
  icon: string;
  /** Set: the launcher uninstalls it (Steam's own dialog). Unset: it goes to the Trash. */
  uninstall_url?: string;
  running: boolean;
}

/** One place that grew (`changes`). */
export interface Grew {
  path: string;
  title: string;
  icon: string;
  grew: number;
  /** Its size now. */
  bytes: number;
  /** What Disko can remove in there right now, and the findings that do it. */
  removable: number;
  findings: string[];
}

export interface Changes {
  /** [unix seconds, free bytes], oldest first, about one an hour. */
  free: [number, number][];
  periods: {
    /** 1, 3 or 7 */
    days: number;
    since: number;
    /** From the files' creation dates, before Disko measured. */
    estimated: boolean;
    grew: number;
    rows: Grew[];
  }[];
}

/** What arrived per hour in the last 30 days and is still there (`timeline`). */
export interface Timeline {
  kinds: { id: string; title: string }[];
  /** [index in `kinds`, start of the hour (unix s), bytes], oldest first. */
  added: [number, number, number][];
}

/** One thing that arrived (`added`). */
export interface Arrived {
  path: string;
  title: string;
  kind: number;
  added: number;
  /** Its size now. */
  bytes: number;
  /** When most of it arrived. */
  at: number;
  /** All of it is from then. */
  whole: boolean;
  /** The finding that removes it; without one it goes to the Trash. */
  finding?: string;
  /** Why it can't go (from here). */
  note?: string;
}

/** One Git worktree (`worktrees`). */
export interface Worktree {
  path: string;
  /** Branch, or the folder name without one. */
  name: string;
  repo: string;
  repo_name: string;
  tool?: string;
  bytes: number;
  last_used?: number;
  state: 'finished' | 'active' | 'unsaved' | 'unpushed' | 'unmerged' | 'kept';
  note: string;
  /** The finding that removes it (finished ones only). */
  finding?: string;
}

export interface MenubarSettings { stay_running: boolean }
