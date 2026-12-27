//! The timeline: what arrived on the disk, hour by hour, and is still there.
//!
//! Everything counts for one of eight kinds, by the folder it is in, so the picture is complete:
//! the kinds add up to every new file of the last 30 days.

use disko_core::{Action, Finding};
use disko_engine::{Added, Engine};
use serde::Serialize;
use std::path::Path;

/// (id, title), in the order they're drawn.
pub const KINDS: [(&str, &str); 8] = [
    ("temp", "Temporary files"),
    ("xcode", "Xcode & simulators"),
    ("agents", "Coding agents"),
    ("tools", "Caches & tools"),
    ("projects", "Projects"),
    ("apps", "Apps & their data"),
    ("files", "Your files"),
    ("system", "macOS & other"),
];

/// Which folder belongs to which kind; the closest one above a file decides. `~` = home.
const ROOTS: &[(&str, usize)] = &[
    ("/private/tmp", 0), ("/private/var/folders", 0), ("/private/var/tmp", 0), ("~/.Trash", 0),
    ("~/Library/Developer", 1), ("/Library/Developer", 1), ("~/Library/Containers/com.apple.CoreDevice.CoreDeviceService", 1), ("/System/Library/AssetsV2/com_apple_MobileAsset_iOSSimulatorRuntime", 1),
    ("~/.t3", 2), ("~/.codex", 2), ("~/.claude", 2), ("~/.cursor", 2), ("~/.gemini", 2), ("~/.local/share/claude", 2), ("~/.local/share/opencode", 2),
    ("~/Library/Caches", 3), ("~/Library/pnpm", 3), ("/opt", 3),
    ("~/Documents", 4), ("~/Developer", 4), ("~/Projects", 4), ("~/Code", 4), ("~/code", 4), ("~/dev", 4), ("~/src", 4), ("~/git", 4), ("~/repos", 4), ("~/GitHub", 4),
    ("/Applications", 5), ("~/Applications", 5), ("~/Library", 5), ("/Library", 5),
    ("~", 6), ("/Users", 6),
    ("/", 7),
];

/// Folders that hold other things: never one thing to remove themselves, however new.
const OPEN: &[&str] = &[
    "~/Library/Developer/CoreSimulator", "~/Library/Developer/CoreSimulator/Devices", "~/Library/Developer/Xcode", "~/Library/Developer/Xcode/DerivedData", "~/Library/Developer/Xcode/Archives",
    "~/.t3/scratch", "~/.t3/worktrees", "~/.t3/userdata", "~/.codex/sessions", "~/.claude/projects", "~/.cache", "~/.local", "~/.local/share", "~/.local/bin", "~/.config",
    "~/Library/Application Support", "~/Library/Containers", "~/Library/Group Containers", "~/Library/Logs", "~/Desktop", "~/Downloads", "~/Pictures", "~/Movies", "~/Music", "/private", "/private/var",
];

/// Chats and history a tool keeps in many files with unreadable names: one line, and the place in
/// Disko that removes them properly.
const HISTORIES: &[(&str, &str)] = &[("~/.codex/sessions", "Codex chats"), ("~/.claude/projects", "Claude Code chats"), ("~/.t3/userdata", "T3 Code history"), ("~/.codex", "Codex data"), ("~/.claude", "Claude Code data")];

#[derive(Debug, Clone, Serialize)]
pub struct Timeline {
    pub kinds: Vec<Kind>,
    /// (kind, start of the hour, bytes), oldest first, 30 days.
    pub added: Vec<(usize, i64, u64)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
}

/// One thing that arrived.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub path: String,
    pub title: String,
    pub kind: usize,
    pub added: u64,
    pub bytes: u64,
    pub at: i64,
    /// It's one thing from then: removable by itself (to the Trash) unless `note` says otherwise.
    pub whole: bool,
    /// The finding that removes it, when Disko knows better than the Trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<String>,
    /// Why it can't go right now or not from here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn full(home: &str, p: &str) -> String {
    p.strip_prefix('~').map(|r| format!("{home}{r}")).unwrap_or_else(|| p.to_string())
}

/// Every root with its kind. Hidden folders in the home folder that aren't an agent's are tools.
fn roots(home: &str) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = ROOTS.iter().map(|(p, k)| (full(home, p), *k)).collect();
    for e in std::fs::read_dir(home).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let p = format!("{home}/{name}");
        if name.starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir()) && !v.iter().any(|(r, _)| *r == p) {
            v.push((p, 3));
        }
    }
    v
}

fn inside(p: &str, dir: &str) -> bool {
    p == dir || p.strip_prefix(dir).is_some_and(|r| r.starts_with('/') || dir == "/")
}

pub fn timeline(engine: &Engine, home: &str, now: i64) -> Timeline {
    let roots = roots(home);
    let paths: Vec<String> = roots.iter().map(|r| r.0.clone()).collect();
    let mut sums: std::collections::BTreeMap<(i64, usize), u64> = Default::default();
    for (r, at, b) in engine.added_by_hour(&paths, now - 30 * 86_400) {
        *sums.entry((at, roots[r].1)).or_default() += b;
    }
    Timeline {
        kinds: KINDS.iter().map(|(id, title)| Kind { id, title }).collect(),
        added: sums.into_iter().map(|((at, k), b)| (k, at, b)).collect(),
    }
}

/// Why a path stays: on the keep list, or a program works in it.
pub type Held<'a> = &'a dyn Fn(&str) -> Option<String>;

/// macOS's folders for this user's temporary files and caches (`/private/var/folders/ab/cd…/T`).
fn darwin_folders() -> Vec<String> {
    let Some(t) = std::fs::canonicalize(std::env::temp_dir()).ok() else { return vec![] };
    let Some(user) = t.ancestors().find(|a| a.parent().and_then(|p| p.parent()) == Some(Path::new("/private/var/folders"))) else { return vec![] };
    let mut v: Vec<String> = ["", "T", "C", "X", "0"].iter().map(|d| user.join(d).to_string_lossy().trim_end_matches('/').to_string()).collect();
    v.extend(user.parent().map(|p| p.to_string_lossy().to_string()));
    v
}

/// What arrived between two moments, largest first.
pub fn added(engine: &Engine, home: &str, from: i64, to: i64, min: u64, findings: &[Finding], held: Held) -> Vec<Row> {
    let roots = roots(home);
    let mut open: Vec<String> = roots.iter().filter(|(p, _)| !p.starts_with(&format!("{home}/.")) || ROOTS.iter().any(|(r, _)| full(home, r) == *p)).map(|r| r.0.clone()).collect();
    open.extend(OPEN.iter().map(|p| full(home, p)));
    open.extend(darwin_folders());
    let rows = engine
        .added_items(from, to, &open, min)
        .into_iter()
        .map(|a| {
            let kind = roots.iter().filter(|(r, _)| inside(&a.path, r)).max_by_key(|(r, _)| r.len()).map(|r| r.1).unwrap_or(7);
            row(home, a, kind, findings, held)
        })
        .collect();
    histories(home, rows)
}

/// Put everything inside one tool's history on one line.
fn histories(home: &str, rows: Vec<Row>) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for r in rows {
        let Some((dir, title)) = HISTORIES.iter().find(|(d, _)| r.finding.is_none() && inside(&r.path, &full(home, d))) else {
            out.push(r);
            continue;
        };
        let path = full(home, dir);
        match out.iter_mut().find(|o| o.path == path) {
            Some(o) => {
                if r.added > o.bytes {
                    o.at = r.at;
                }
                o.added += r.added;
            }
            None => out.push(Row { title: title.to_string(), path, whole: false, note: Some("Remove chats in Agent Sessions".into()), bytes: r.added, ..r }),
        }
    }
    out.sort_by(|a, b| b.added.cmp(&a.added));
    out
}

fn row(home: &str, a: Added, kind: usize, findings: &[Finding], held: Held) -> Row {
    // A finding for exactly this, for the thing this is part of, or making up most of it.
    let f = findings.iter().filter(|f| !matches!(f.action, Action::Inspect) && !f.paths.is_empty()).find(|f| {
        f.paths.contains(&a.path) || f.paths.iter().any(|p| inside(&a.path, p)) || a.whole && f.paths.iter().all(|p| inside(p, &a.path)) && f.bytes >= a.bytes / 10 * 8
    });
    let sim = a.path.strip_prefix(&format!("{home}/Library/Developer/CoreSimulator/Devices/")).map(|r| r.split('/').next().unwrap_or(r).to_string());
    let name = a.path.rsplit('/').next().unwrap_or(&a.path).to_string();
    let title = if let Some(udid) = &sim {
        let info = disko_clutter::util::plist_dict(Path::new(&format!("{home}/Library/Developer/CoreSimulator/Devices/{udid}/device.plist")));
        let device = info.as_ref().and_then(|d| disko_clutter::util::plist_str(d, "name")).unwrap_or_else(|| udid.clone());
        if name == *udid || name == "data" { format!("{device} (simulator)") } else { format!("{device} › {name}") }
    } else if a.kind == "other" {
        format!("Small files in {}", crate::history::place(home, &a.path).0)
    } else {
        match f.filter(|f| f.paths.len() == 1 && f.paths[0] == a.path) {
            Some(f) => f.title.clone(),
            None => crate::history::place(home, &a.path).0,
        }
    };
    let protected = disko_core::paths::is_protected(Path::new(&a.path));
    let worktree = ["/.t3/worktrees/", "/.codex/worktrees/", "/.claude/worktrees/", "/.cursor/worktrees/"].iter().any(|w| a.path.contains(w));
    let why = held(&a.path);
    let note = if why.is_some() && (a.whole || f.is_some()) {
        why
    } else if let Some(f) = f {
        f.busy.clone()
    } else if sim.is_some() {
        Some("Erase or delete it on Xcode’s page in Apps".into())
    } else if worktree {
        Some("Not finished yet. See Worktrees".into())
    } else if a.path.starts_with("/private/var/") {
        Some("Programs may be using it. Old leftovers show up in Clutter".into())
    } else if protected || kind == 7 {
        Some("macOS needs it".into())
    } else if !a.whole {
        Some("Mixed with older files. Open the folder to pick".into())
    } else {
        None
    };
    Row { title, kind, added: a.added, bytes: a.bytes, at: a.at, whole: a.whole, finding: if note.is_none() { f.map(|f| f.id.clone()) } else { None }, note, path: a.path }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disko_core::{Category, Safety, Source};

    fn finding(id: &str, path: &str, bytes: u64, busy: Option<&str>) -> Finding {
        Finding {
            id: id.into(), rule: "r".into(), category: Category::Build, title: "Meal".into(), detail: None, icon: "x".into(), paths: vec![path.into()], bytes, shared: 0, last_used: None,
            safety: Safety::Safe, action: Action::Delete, regrows: true, why: String::new(), busy: busy.map(String::from), admin: false, source: Source::Builtin,
        }
    }
    fn added(path: &str, whole: bool) -> Added {
        Added { path: path.into(), kind: if whole { "dir" } else { "other" }, added: 90, bytes: 100, whole, at: 0 }
    }

    #[test]
    fn says_how_each_thing_can_go() {
        let list = [finding("exact", "/private/tmp/build", 100, None), finding("most", "/private/tmp/job/derived", 95, None), finding("busy", "/private/tmp/live", 100, Some("Xcode is building"))];
        let r = |p: &str, whole: bool| row("/Users/a", added(p, whole), 0, &list, &|p| p.contains("keepme").then(|| "On your keep list".to_string()));
        assert_eq!((r("/private/tmp/build", true).finding.as_deref(), r("/private/tmp/build", true).title.as_str()), (Some("exact"), "Meal"));
        assert_eq!(r("/private/tmp/build/sub", true).finding.as_deref(), Some("exact"), "part of something Disko removes as a whole");
        assert_eq!(r("/private/tmp/job", true).finding.as_deref(), Some("most"));
        assert_eq!(r("/private/tmp/live", true).note.as_deref(), Some("Xcode is building"));
        assert_eq!(r("/private/tmp/keepme", true).note.as_deref(), Some("On your keep list"));
        let plain = r("/private/tmp/shots", true);
        assert_eq!((plain.finding, plain.note), (None, None), "goes to the Trash");
        assert!(r("/Users/a/Library/Developer/CoreSimulator/Devices/X-1", true).note.unwrap().contains("Xcode"));
        assert!(r("/Users/a/Documents/app", false).note.unwrap().contains("older"));
        assert!(r("/Users/a/.t3/worktrees/App/x", true).note.unwrap().contains("Worktrees"));
        assert!(r("/private/var/folders/ab/cd/T/thing", true).note.unwrap().contains("Programs"));
        let day = |d: &str| row("/Users/a", added(&format!("/Users/a/.codex/sessions/2026/12/{d}"), true), 2, &[], &|_| None);
        let one = histories("/Users/a", vec![day("23"), day("24"), r("/private/tmp/shots", true)]);
        assert_eq!(one.iter().map(|r| (r.title.as_str(), r.added)).collect::<Vec<_>>(), vec![("Codex chats", 180), ("shots", 90)]);
        assert!(one[0].note.is_some());
    }

    #[test]
    fn the_temporary_folder_itself_is_never_offered() {
        let t = std::fs::canonicalize(std::env::temp_dir()).unwrap().to_string_lossy().trim_end_matches('/').to_string();
        if t.starts_with("/private/var/folders/") {
            assert!(darwin_folders().contains(&t), "{t}");
        }
    }

    #[test]
    fn every_place_has_one_kind_and_home_dot_folders_are_tools() {
        let of = |p: &str| ROOTS.iter().map(|(r, k)| (full("/Users/a", r), *k)).filter(|(r, _)| inside(p, r)).max_by_key(|(r, _)| r.len()).unwrap().1;
        assert_eq!((of("/private/tmp/x"), of("/Users/a/Library/Developer/Xcode"), of("/Users/a/Library/Mail"), of("/Users/a/Downloads/x"), of("/usr/x")), (0, 1, 5, 6, 7));
    }
}
