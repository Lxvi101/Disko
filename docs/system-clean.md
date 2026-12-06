# System cleanup

Findings appear in Clutter during Disko's automatic scan. Apps can also reset selected data without uninstalling the bundle. Move-to-Trash operations count toward available space after the Trash is emptied.

| Area | Behavior |
| --- | --- |
| Opened Mail attachments | Offers only readable, unedited copies under Mail Downloads. Rechecks them before moving them to Trash and skips them while Mail is open. Mailbox attachments and Mail Trash are managed in Mail. |
| Mounted-volume Trash | Hold to empty within Clutter's Trash category. Disko verifies the mount and the current user's Trash folder before permanently deleting anything. |
| Local Time Machine snapshots | Lists dated Time Machine snapshots and uses `tmutil` to remove local restore points for a selected timestamp. The command applies to that timestamp on all mounted disks. macOS does not supply their individual sizes. |
| Cloud downloads | Looks for large, idle local copies. Foundation must confirm both complete upload and absence of conflicts. It checks again when asked to remove the download. Files without a clear provider answer stay local. |
| Similar images | Looks at ordinary image files outside Photos libraries and recognizable projects. Keeps a reference copy per visual group and compares the files again before moving a candidate to Trash. Image comparisons are bounded and cached. |
| Preferences, caches and disk images | Reports readable invalid preferences, known App Store staging, stale app-owned Darwin caches, and older disk images. Disk images are checked against the mount list again before cleanup. |
| Download lists | Clears only download records from supported Chromium browser databases and the macOS download-record database after saving consistent backups in Trash. Safari's dedicated downloads list moves to Trash. Quit the browser first. |
| App reset | Moves explicitly selected, exclusively owned user data to Trash and keeps the app. Quit the app first. Shared, system, or vendor-managed data requires its owner. |

The storage audits explain document versions, Photos library cleanup, login items, deleted-user archives, system caches and logs, Topaz model payloads, and app localizations and architecture slices. These are inspection findings. The bundle size estimate covers top-level localizations and the main executable.

Some scans require Full Disk Access. Firefox download history and provider eviction without confirmed upload status are outside this coverage. Existing 1.0 flows still handle app uninstall, sandboxed caches, backups, Xcode support files, superseded agent releases, and agent worktrees.
