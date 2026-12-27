# Disko 1.0 build contract

Disko 1.0 is a rebuild. Ethos: **get this Mac back as close as possible to how it was when it left
the factory.** One automatic scan, live results, deep deterministic findings, instant removals,
no pop-ups, visual over verbose. Agents use Disko through an MCP server, not a chat sidebar.

Old code (0.6) lives in `legacy/` as read-only reference. Port ideas and good code from it; do not
port its UX (many scan modes, quarantine flow, modal confirmations, label spam).

## Layout

| Path | Owner | What |
|---|---|---|
| `src-tauri/crates/core` | lead | Shared types (`Finding`, `TreeNode`, `VolumeInfo`, `WalkMatcher` …) and the only remove/trash ops. |
| `src-tauri/crates/engine` | engine agent | One whole-disk scan, in-memory tree, snapshot, FSEvents live updates, volume accounting. |
| `src-tauri/crates/clutter` | clutter agent | Rules (data-driven) + probes (targeted deterministic checks) → `Finding`s; cleaning. |
| `src-tauri/crates/apps` | apps agent | Installed apps with their data + leftovers, uninstall; coding-agent sessions per tool/project/session. |
| `src-tauri/crates/memory` | memory agent | Keep list, learned rules, routines, community rule pack; MCP server (`disko --mcp`). |
| `src-tauri/src` | lead | Tauri app: commands + events wiring the crates together. CLI entry points. |
| `src` | frontend agent | React UI. |

Each crate depends only on `disko-core` (+ external crates), except `memory`'s MCP module, which
uses all crates. Build and test your crate alone: `cargo test -p disko-<name> -j 4` from
`src-tauri/`. **This Mac has 16 GB RAM: always `-j 4`, and wrap cargo in
`flock /tmp/fd-build.lock cargo …` so only one build runs at a time.** Do not edit another
owner's directory; ask the lead (in your final report) for core changes you need.

Disko's own footprint: one snapshot in `~/Library/Caches/app.disko` (target < 50 MB for a
full disk), settings/memory in `~/Library/Application Support/app.disko` (with `history.json`: folder sizes every 6 h and free space
every hour, thinned to two weeks). Nothing else.

## Removal model (no quarantine, no modals)

- `Safety::Safe` (rebuildable, regrows): `Action::Delete` or a tool `Command`. One tap.
- `Safety::Review`: `Action::Trash` (macOS Trash, Undo via `ops::put_back`). One tap, Undo toast.
- Review actions can also remove a local cloud download, clear a download list with a backup,
  remove a dated Time Machine snapshot, or explain an action available only through the owner.
  See [System cleanup](system-clean.md).
- Root-owned: `admin: true` → one macOS authorization prompt for the batch (`ops::delete_as_admin`).
- Keep list always wins. In-use paths (`busy`) are skipped.
- Category `temp`: items in /tmp and `$TMPDIR` owned by you and untouched for a day (agent
  sessions, builds, test runs). Safe after 3 days (when macOS would clear `$TMPDIR` itself),
  Review before. Sockets, locks and system names are never offered; items a process works in,
  runs from or names on its command line are `busy`.
- Clutter totals count only what can go now. `busy` also marks what Disko can't remove: root-owned
  items that only go to the Trash, and items the last clean skipped (in use: rechecked every
  ~15 s) or that were refused (until the next scan). Paths System Integrity Protection guards
  are never findings. When two findings cover the same space, only one is listed (Disko's own
  rule over a learned/community one; the containing one over the nested one).
- Free space is always the real number (`volume`); the UI never adds an estimate to it. `CleanResult.freed` and
  `Finding.bytes` leave out blocks shared with copies elsewhere (`core::reclaim`); `shared` has those.
- Moving to the Trash frees nothing. What Disko trashed is remembered (`core::trashlog`), so it can be
  shown and emptied without Full Disk Access.
- Agents (MCP) never delete permanently: findings go to the Trash or run the owning tool's command.
  Rules from agents and the community pack are always `Review` and never run in routines.
- After any removal the engine drops those paths from its tree immediately and the UI updates
  without a rescan. Changes made outside Disko arrive through FSEvents within ~1 s.

## Tauri commands (frontend ↔ app)

All return JSON matching `crates/core/src/types.rs` (camelCase is NOT used; fields are snake_case).

| Command | Args | Returns |
|---|---|---|
| `boot` | – | `{ version, home, full_disk_access: bool, volume: VolumeInfo, snapshot_age_s: number\|null }` and starts the scan automatically |
| `rescan` | – | `null` (restarts the one scan) |
| `tree` | `{ path: string\|null, depth: number }` | `TreeNode` (null path = root "/"; `protected: true` on nodes the protected-path guard refuses to remove, so the UI never offers to) |
| `search` | `{ query: string, limit?: number }` | `TreeNode[]` (flat, no children) |
| `clutter` | – | `Finding[]` (current set) |
| `clean` | `{ ids: string[], paths: string[] }` | `CleanResult` |
| `undo` | `{ trashed: Trashed[] }` | `{ restored: number, failed: CleanFailure[] }` |
| `apps` | – | `AppInfo[]` |
| `app_storage` | `{ path: string }` (app bundle path, for apps with `storage: true`) | `AppStorage \| null`; its items become cleanable by id through `clean` |
| `uninstall` | `{ paths: string[] }` (app bundle paths) | `CleanResult` (app + its data + leftovers to Trash) |
| `reset_app` | `{ app: string, paths: string[] }` (bundle path and selected owned data paths) | `CleanResult` (data to Trash, app stays installed) |
| `sessions` | – | `AgentTool[]` |
| `memory` | – | `Memory` |
| `memory_update` | `{ op: MemoryOp }` | `Memory` |
| `routine_run` | `{ id: string }` | `CleanResult` |
| `reveal` / `open` / `quicklook` | `{ path }` | `null` |
| `open_full_disk_access` | – | `null` (opens System Settings pane) |
| `changes` | – | `{ free: [unix s, bytes][], periods: { days, since, estimated, grew, rows: Grew[] }[] }`: free space about once an hour, and what grew in the last 1, 3 and 7 days. `Grew` = `{ path, title, icon, grew, bytes, removable, findings }`; `findings` are the ids that can go from there now. `estimated`: from creation dates seen by a full scan, before Disko took notes. |
| `timeline` | – | `{ kinds: { id, title }[], added: [kind, unix s, bytes][] }`: what arrived per hour in the last 30 days and is still there. Each file counts once, at its creation, for the kind of the closest known folder above it; APFS clones count 0. Kept live by the engine (`Tree::born`) and saved in the snapshot. |
| `added` | `{ from: unix s, to: unix s }` | `Arrived[]` = `{ path, title, kind, added, bytes, at, whole, finding?, note? }`, largest first: a folder when (nearly) all of it arrived then, otherwise what's new inside it. `finding` removes it; without `finding` and `note` it goes to the Trash; `note` says why it stays. |
| `worktrees` | – | `Worktree[]` = `{ path, name, repo, repo_name, tool?, bytes, last_used?, state, note, finding? }`: every linked Git worktree, found through the `.git/worktrees` folders the scan saw. `state`: `finished` (in the main branch, no changed, untracked or unusual ignored files, untouched for a day), `active`, `unsaved`, `unpushed`, `unmerged`, `kept`. Only finished ones have a finding (`agents.worktree`, `git worktree remove` without `--force`). |
| `large_files` | `{ minBytes?: number, limit?: number }` | `LargeFile[]`: your biggest files from the tree (home + /Users/Shared; `~/Library` only for iCloud Drive and cloud folders; never inside app bundles, libraries, `.git`, container engines' data or tools' hidden databases). Kept files are left out. |
| `cloud_places` | – | `CloudPlace[]`: iCloud Drive, every `~/Library/CloudStorage` account (Google Drive, Dropbox, OneDrive, Box …) and Photos libraries, with local vs cloud-only bytes (from `SF_DATALESS`, nothing is downloaded) and the biggest downloaded items |
| `offload` | `{ paths: string[] }` (inside iCloud Drive or a cloud folder) | `CleanResult`: local copies evicted (`NSFileManager.evictUbiquitousItem`), files stay in the cloud. `freed` = local bytes given back, `removed` = fully offloaded paths, `failed` per file (e.g. not uploaded yet). Nothing is deleted. |
| `games` | – | `Game[]`: Steam games (`steam://uninstall/<id>` asks Steam) and CrossOver bottles (Trash) |
| `launcher_uninstall` | `{ id: "steam:<appid>" }` | `null` (opens Steam's own uninstall dialog) |
| `open_photos` | – | `null` |
| `delete_sessions` | `{ sessions: { tool, id, paths, db_bytes }[] }` | `CleanResult`: Codex threads through `codex delete --force <id>` (permanent; Codex keeps its database right and frees the space; skipped while a Codex writer holds the thread), then leftover images to the Trash; all other sessions' paths to the Trash through `clean` |
| `t3_doctor_fix` | – | `null` (opens Terminal running `~/.t3/bin/t3 doctor --fix`, T3's own database repair) |
| `clean_safe` | – | `CleanResult` (every Safe, not-busy, not-admin finding: the menu bar popover's Clean) |
| `show_main` | – | `null` (hides the popover, shows the main window) |
| `menubar_settings` / `set_menubar_settings` | – / `{ settings: { stay_running: bool } }` | `{ stay_running }` / `null`. With `stay_running`, closing the window keeps Disko in the menu bar. |
| `install_cli` / `cli_installed` | – | path of the `disko` link (in `/opt/homebrew/bin`, `/usr/local/bin` or `~/.local/bin`) / that path or `null` |

The menu bar item shows free space; left click opens the `popover` window (`index.html#popover`,
300×264, hides on blur), right click a menu (Open Disko, Keep Running in Menu Bar, Quit).

`disko <command>` (through the installed link, or `Disko <command>`): `status` (default), `clutter`,
`large [--min 500MB]`, `cloud`, `games`, `explain <path>`, `clean <id|path>… [--dry-run]`,
`offload <path>…`; `--json` everywhere. It reads the app's snapshot (scans when there is none).
`clean` follows the MCP rules: Trash or the owning tool's command, never permanent.

`changes`, `added [--hours 24]` and `worktrees` print the same as the commands above.

## Events (app → frontend)

| Event | Payload |
|---|---|
| `scan:progress` | `ScanProgress` (~4/s) |
| `scan:tree` | `TreeNode` root, depth 3, while walking (~1/s) and once at the end |
| `clutter:upsert` | `Finding[]` (new or changed; replace by id) |
| `clutter:remove` | `string[]` finding ids that no longer exist |
| `tree:changed` | `{ paths: string[] }` folders whose totals changed (removal or FSEvents); refetch visible |
| `volume` | `VolumeInfo` |
| `changes` | `null`: a scan finished, `changes`, `timeline` and `worktrees` are new |
| `memory` | `Memory` (changed, e.g. by an agent over MCP) |
| `popover:shown` | `null`, to the popover window each time it opens |

## Apps & sessions types (owned by apps agent, mirrored in `src/lib/types.ts`)

```ts
AppInfo   { name, bundle_id, path, version?, icon: "app:<path>", app_bytes, data_bytes,
            data_paths: string[], last_used?: number, running: boolean, apple: boolean,
            storage: boolean }   // storage: has an `app_storage` page
AppStorage   { app: { name, path, icon, version?, profile: "xcode"|"adobe"|"browser"|"electron" },
               bytes, groups: StorageGroup[] }
StorageGroup { id, title, icon, bytes, note?: string, items: Finding[] }
// The full per-app inventory the user picks from (every simulator, runtime, device-support
// version, DerivedData project, archive, cache folder; Adobe media/disk caches and data of older
// versions; browser caches per profile; Electron caches; older bundled CLI versions). Items are
// ordinary Findings: same keep list, guard, busy checks and actions. Simulators and runtimes are
// removed with `xcrun simctl delete` / `simctl runtime delete` (Command; `env DEVELOPER_DIR=…`
// when xcode-select points at the Command Line Tools); runtime items share id, rule and command
// with the clutter crate's runtime findings. Right before removing, `storage::recheck` keeps
// items that became busy (a simulator booted, an Adobe app opened, a CLI version now in use).
AgentTool { tool: "claude-code"|"codex"|"t3code"|"cursor"|…, name, icon, bytes,
            projects: AgentProject[] }
AgentProject { name, path?: string, bytes, last_used?: number, sessions: AgentSession[] }
AgentSession { id, title?: string, bytes, started?: number, last_used?: number, paths: string[] }
```

## Memory types (owned by memory agent)

```ts
Memory   { keep: KeepEntry[], rules: LearnedRule[], routines: Routine[], community: { enabled, rules: number, updated?: number } }
KeepEntry   { id, pattern, note?, source: "user"|"agent", added: number }      // pattern: absolute path or glob with ~
LearnedRule { id, pattern, category, title, why, regrows, safety, source: "user"|"agent"|"community", added, shared: boolean }
Routine     { id, title, select: { categories?: Category[], rules?: string[] }, every_days, min_age_days, enabled, last_run?: number, last_freed?: number }
MemoryOp    { type: "keep", pattern, note? } | { type: "unkeep", id, source?: "user"|"agent" } | { type: "add-rule", rule }
            | { type: "remove-rule", id } | { type: "set-routine", routine } | { type: "remove-routine", id }
            | { type: "community", enabled }
```
