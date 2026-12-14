# Disko 1.0 frontend

- `main.tsx` mounts the app (or the menu bar popover, `popover/Popover.tsx`, when the URL hash is `#popover`) and makes every `.drag-region` move the window (WKWebView ignores `-webkit-app-region`).
- `App.tsx` is the shell of a native Mac utility: `Sidebar` (sections from `components/shell/nav.ts` in ⌘1–9 order, with counts, the disk bar and scan state), a 52 px `Toolbar` per section, the section, a `StatusBar` while something is selected (Always Keep, Remove), `Toasts` (Undo) and `UpdatePrompt`.
- Look: Mac sizes (13 px text, 24–28 px controls, 26 px table rows), flat surfaces, one accent, glass only on floating things. Sections put their count line in `<ToolbarSub>` and their controls in `<ToolbarItems>`, and build lists from the classes in `index.css` (`.th`, `.tr`, `.zebra`, `.sizebar`, `.field`, `.seg`). Short settings-style lists use `components/ui/Group`. `sections/Clutter.tsx` is the reference.
- `store.ts` (zustand) holds everything plus the one removal flow: anything selected anywhere becomes a `SelItem`, `remove()` hides it right away (`gone`), calls `clean`/`uninstall`, and offers Undo for trashed items.
- `lib/api.ts` is the only door to the app (Tauri `invoke`/`listen`). Without `window.__TAURI_INTERNALS__` it uses `lib/mock.ts`, a fake Mac with a streaming ~8 s scan, so `bun run dev` shows the whole UI.
- `lib/types.ts` mirrors `crates/core/src/types.rs` and docs/contract.md (snake_case). `lib/categories.ts` defines each category's colour + icon once. `lib/icons.tsx` has glyphs, app icons and node icons.
- `sections/space/`: `model.ts` (fetch + live refresh + hidden-space slices), `Sunburst` (canvas, clutter halo), `Bubbles` (pack), `Blocks` (treemap), `FolderList` (side list + list view).
- `sections/`: `Clutter`, `LargeFiles`, `Apps` (with `AppStorage`, an app's storage page: every simulator, runtime, cache …), `Cloud`, `Agents`, `Memory`, `Settings`.
