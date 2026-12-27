# Disko

**A factory-fresh Mac, always.**

Disko finds everything that piled up since your Mac left the factory: build output, caches,
package downloads, old versions of tools next to the ones you use, leftovers of apps you deleted,
installers that already did their job, coding-agent histories. Then it gets rid of it.

- **One scan, automatic.** Open Disko and it's already looking. The whole disk, live: the map
  grows while it scans, and clutter shows up within a second.
- **Gone means gone.** Remove something and the map updates instantly. Rebuildable stuff is
  deleted in one tap; anything that needs your judgment goes to the Trash with Undo. No pop-ups.
- **See where the space went.** Sunburst, bubbles, blocks or a list. Even the space a file
  scan can't see (snapshots, macOS volumes, swap) is explained.
- **What happened to my space?** The Overview shows free space over time, what grew in the last
  days, and what to remove to get space back, best first.
- **Timeline.** Everything that arrived in the last 30 days as one stream that widens as your disk
  fills. Point at a moment, see exactly what came in, and take it out again.
- **Worktrees.** Every Git worktree your coding agents left behind, by repository. Finished ones
  go in one click through Git; ones with unsaved or unpushed work say so and stay.
- **Deep, not superficial.** Old Node, Python and Rust toolchains nothing uses, superseded
  Claude Code and Codex releases, obsolete editor extensions, ZIPs already unpacked next to
  themselves, Xcode device symbols for iOS versions you no longer run, simulator runtimes,
  Homebrew leftovers, Adobe payloads, dead launch agents…
- **Apps and agents.** Every app with all its data. Every Claude Code, Codex and T3 Code
  session in one list: running now, left behind, worktrees already pushed, old. Codex threads
  are deleted the Codex way so its database shrinks too. In Apps, reset selected app data while
  keeping the app installed.
- **Mac storage.** Review local Time Machine snapshots, opened Mail attachments, cloud
  downloads, similar images, download histories and Trash on mounted drives. [Cleanup details](docs/system-clean.md)
- **Large files and the cloud.** Your biggest files on their own page, by kind. iCloud Drive,
  Google Drive, Dropbox & co.: see what's downloaded and offload it (it stays in the cloud).
- **Temporary files.** Leftovers in /tmp and your temporary folder from agent sessions and builds.
- **Games.** Steam games uninstall through Steam; CrossOver bottles go to the Trash.
- **Menu bar and Terminal.** Free space in the menu bar, and a `disko` command
  (`disko large`, `disko clutter`, `disko clean <id>`).
- **Memory.** Tell Disko what to keep and what to always clean ("build files every 2 days").
- **Built for agents.** Disko is an MCP server: your coding agent can ask where the space went,
  explain any path, clean, and teach Disko new kinds of clutter. Connect it from the Memory tab.

Disko protects system files, keychains, cloud originals, mailbox data and anything on your
keep list. Personal files require review. Tools with their own cleanup command (Homebrew, npm,
uv, Xcode simulators…) are cleaned with that command.

## Download

Get the latest `.dmg` from [Releases](https://github.com/Lxvi101/Disko/releases/latest).
Universal, signed and notarized, and it updates itself. Give it Full Disk Access to see everything.

## Build

macOS 12+, [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```sh
bun install
bun run tauri dev                       # run it
cd src-tauri && cargo test --workspace  # tests
```

`Disko --mcp` runs the MCP server; `Disko --bench` prints a full scan summary as JSON.
Where things live: [AGENTS.md](AGENTS.md).

## License

MIT
