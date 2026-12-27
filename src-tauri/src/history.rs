//! What changed on the disk: free space over time, and which folders grew.
//!
//! Every few hours Disko notes how big each larger folder is, and free space once an hour, in one
//! small file. Comparing then and now answers "where did my space go?". A full scan fills in the
//! days before the first note from the files' creation dates (`estimated`): that misses files that
//! grew in place, never the other way round.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// Folders smaller than this aren't remembered.
pub const MIN_FOLDER: u64 = 50_000_000;
/// How many levels down folders are remembered.
pub const DEPTH: usize = 7;
/// Growth below this isn't worth a line.
const MIN_GROWTH: i64 = 300_000_000;

/// Folder sizes at one moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub at: i64,
    /// Worked out from creation dates, not measured then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
    pub folders: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// (unix seconds, free bytes), oldest first.
    #[serde(default)]
    pub free: Vec<(i64, u64)>,
    /// Oldest first.
    #[serde(default)]
    pub notes: Vec<Note>,
}

/// One place that grew.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Grew {
    pub path: String,
    pub title: String,
    pub icon: &'static str,
    /// How much it grew, and how big it is now.
    pub grew: u64,
    pub bytes: u64,
    /// Of what's in there, what Disko can remove right now.
    pub removable: u64,
    pub findings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Period {
    /// 1, 3 or 7: what was asked for. The note compared with is at `since`.
    pub days: i64,
    pub since: i64,
    pub estimated: bool,
    pub grew: u64,
    pub rows: Vec<Grew>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changes {
    pub free: Vec<(i64, u64)>,
    pub periods: Vec<Period>,
}

pub fn file() -> PathBuf {
    disko_core::paths::support_dir().join("history.json")
}

impl History {
    pub fn load(path: &Path) -> History {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let Ok(b) = serde_json::to_vec(self) else { return };
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    /// Note free space, at most once an hour. True when something was added.
    pub fn note_free(&mut self, now: i64, free: u64) -> bool {
        if self.free.last().is_some_and(|(t, _)| now - t < HOUR) {
            return false;
        }
        self.free.push((now, free));
        self.free.retain(|(t, _)| now - t < 30 * DAY);
        true
    }

    /// Is it time to note folder sizes again?
    pub fn wants_note(&self, now: i64) -> bool {
        self.notes.iter().rev().find(|n| !n.estimated).is_none_or(|n| now - n.at >= 6 * HOUR)
    }

    pub fn note(&mut self, now: i64, folders: BTreeMap<String, u64>) {
        self.notes.push(Note { at: now, estimated: false, folders });
        self.thin(now);
    }

    /// Fill in the days before the first real note: today's sizes without what arrived since then
    /// (`added(since)`, by folder).
    pub fn estimate(&mut self, now: i64, folders: &BTreeMap<String, u64>, added: &dyn Fn(i64) -> Vec<(String, u64)>) {
        self.notes.retain(|n| !n.estimated);
        let first = self.notes.first().map(|n| n.at).unwrap_or(now);
        for days in [1, 3, 7] {
            let at = now - days * DAY;
            if at >= first {
                continue; // measured already
            }
            let new: BTreeMap<String, u64> = added(at).into_iter().collect();
            let folders = folders
                .iter()
                .map(|(p, b)| (p.clone(), b.saturating_sub(new.get(p).copied().unwrap_or(0))))
                .filter(|(_, b)| *b >= MIN_FOLDER)
                .collect();
            self.notes.push(Note { at, estimated: true, folders });
        }
        self.notes.sort_by_key(|n| n.at);
    }

    /// Keep every note of the last two days, then one a day for two weeks.
    fn thin(&mut self, now: i64) {
        let mut day = i64::MIN;
        self.notes.retain(|n| {
            let age = now - n.at;
            if age < 2 * DAY {
                return true;
            }
            let d = n.at.div_euclid(DAY);
            let first = d != day;
            day = d;
            age < 15 * DAY && first
        });
    }

    /// The note to compare with for "the last `days` days": the newest one at least that old, or
    /// the oldest there is.
    fn before(&self, now: i64, days: i64) -> Option<&Note> {
        let want = now - days * DAY + 2 * HOUR;
        self.notes.iter().rev().find(|n| n.at <= want).or_else(|| self.notes.first()).filter(|n| now - n.at > HOUR)
    }

    /// What grew in the last 1, 3 and 7 days. `removable` says what can go from a folder now.
    pub fn changes(&self, now: i64, home: &str, folders: &BTreeMap<String, u64>, removable: &dyn Fn(&str) -> (u64, Vec<String>)) -> Changes {
        let mut periods: Vec<Period> = Vec::new();
        for days in [1, 3, 7] {
            let Some(n) = self.before(now, days) else { continue };
            if periods.iter().any(|p| p.since == n.at) {
                continue;
            }
            let mut rows: Vec<Grew> = grown(home, folders, &n.folders)
                .into_iter()
                .map(|(path, grew)| {
                    let (title, icon) = place(home, &path);
                    let (removable, findings) = removable(&path);
                    Grew { bytes: folders.get(&path).copied().unwrap_or(0), title, icon, grew, removable, findings, path }
                })
                .collect();
            rows.sort_by(|a, b| b.grew.cmp(&a.grew));
            periods.push(Period { days, since: n.at, estimated: n.estimated, grew: rows.iter().map(|r| r.grew).sum(), rows });
        }
        Changes { free: self.free.clone(), periods }
    }
}

/// Places people know by another name than their folder's. Growth inside one is shown as that
/// place, not as the folder with an unreadable name deep in it. `~` is the home folder.
const PLACES: &[(&str, &str, &str)] = &[
    ("~/Library/Developer/CoreSimulator", "Simulators", "xcode"),
    ("~/Library/Developer/Xcode/DerivedData", "Xcode builds", "xcode"),
    ("~/Library/Developer/Xcode/Archives", "Xcode archives", "xcode"),
    ("~/Library/Containers/com.apple.CoreDevice.CoreDeviceService", "Device installs", "xcode"),
    ("~/Library/Developer/Xcode/iOS DeviceSupport", "Device symbols", "xcode"),
    ("/Library/Developer/CoreSimulator", "Simulator runtimes", "xcode"),
    ("/System/Library/AssetsV2", "macOS downloads", "system"),
    ("/private/tmp", "Temporary files", "folder"),
    ("/private/var/folders", "System caches", "folder"),
    ("/private/var/vm", "Sleep image", "system"),
    ("~/.t3/worktrees", "T3 worktrees", "branch"),
    ("~/.t3/scratch", "T3 scratch chats", "t3"),
    ("~/.t3/userdata", "T3 history", "t3"),
    ("~/.codex", "Codex", "codex"),
    ("~/.claude", "Claude Code", "claude"),
    ("~/.Trash", "Trash", "trash"),
    ("~/.npm", "npm", "node"),
    ("~/.cargo", "Cargo", "rust"),
    ("~/.rustup", "Rust toolchains", "rust"),
    ("~/.cache", "Tool caches", "folder"),
    ("~/Library/Caches", "App caches", "folder"),
    ("~/Library/Messages", "Messages", "folder"),
    ("~/Library/Mail", "Mail", "folder"),
    ("~/Downloads", "Downloads", "folder"),
    ("~/Pictures", "Pictures", "folder"),
    ("~/Movies", "Movies", "folder"),
    ("~/Music", "Music", "folder"),
];

/// Folder names every project has.
const VAGUE: &[&str] = &["target", "build", ".build", "dist", "out", "repo", "src", "data", "cache", "Cache", "Caches", "artifacts", "work", "tmp", "node_modules", "assets", "models", "vendor"];

fn known(home: &str, path: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    PLACES.iter().find(|(p, _, _)| match p.strip_prefix('~') {
        Some(rest) => path.strip_prefix(home) == Some(rest),
        None => path == *p,
    })
}

pub fn place(home: &str, path: &str) -> (String, &'static str) {
    if let Some((_, title, icon)) = known(home, path) {
        return (title.to_string(), icon);
    }
    let mut up = path.rsplit('/');
    let name = up.next().unwrap_or(path);
    // "target" or "build" alone says nothing.
    if let (true, Some(parent)) = (VAGUE.contains(&name), up.next().filter(|p| !p.is_empty())) {
        return (format!("{} › {name}", parent.trim_start_matches('.')), "folder");
    }
    (name.trim_end_matches(".app").trim_start_matches('.').to_string(), "folder")
}

/// Folders that grew, each as deep as the growth stays in one place, none inside another.
fn grown(home: &str, now: &BTreeMap<String, u64>, then: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut kids: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for p in now.keys().filter(|p| *p != "/") {
        let parent = p.rfind('/').map(|i| if i == 0 { "/" } else { &p[..i] }).unwrap_or("/");
        kids.entry(parent).or_default().push(p);
    }
    fn look(p: &str, home: &str, now: &BTreeMap<String, u64>, then: &BTreeMap<String, u64>, kids: &BTreeMap<&str, Vec<&str>>) -> Vec<(String, u64)> {
        let delta = now.get(p).copied().unwrap_or(0) as i64 - then.get(p).copied().unwrap_or(0) as i64;
        let own = || if delta >= MIN_GROWTH { vec![(p.to_string(), delta as u64)] } else { vec![] };
        if known(home, p).is_some() {
            return own();
        }
        let below: Vec<(String, u64)> = kids.get(p).into_iter().flatten().flat_map(|k| look(k, home, now, then, kids)).collect();
        let sum: u64 = below.iter().map(|r| r.1).sum();
        // Spread over many small things: the folder itself says it better. Not for the folders
        // everything is in.
        let broad = p == "/" || p == "/Users" || p == home || p == "/private" || p.ends_with("/Library") || p.ends_with("/Application Support");
        if below.is_empty() || !broad && (sum as i64) < delta / 2 { own() } else { below }
    }
    look("/", home, now, then, &kids)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn map(list: &[(&str, u64)]) -> BTreeMap<String, u64> {
        list.iter().map(|(p, b)| (p.to_string(), b * GB)).collect()
    }
    fn nothing(_: &str) -> (u64, Vec<String>) {
        (0, vec![])
    }

    #[test]
    fn says_what_grew_by_its_known_name() {
        let then = map(&[("/", 300), ("/Users", 200), ("/Users/a", 200), ("/Users/a/Library", 100), ("/Users/a/Dev", 50), ("/Users/a/Dev/app", 10), ("/private", 5), ("/private/tmp", 1)]);
        let now = map(&[
            ("/", 360), ("/Users", 240), ("/Users/a", 240), ("/Users/a/Library", 125), ("/Users/a/Library/Developer", 25), ("/Users/a/Library/Developer/CoreSimulator", 25),
            ("/Users/a/Library/Developer/CoreSimulator/Devices", 25), ("/Users/a/Dev", 65), ("/Users/a/Dev/app", 25), ("/private", 25), ("/private/tmp", 21),
        ]);
        let mut h = History::default();
        h.note(0, then);
        let c = h.changes(DAY, "/Users/a", &now, &|p| if p == "/private/tmp" { (7 * GB, vec!["t".into()]) } else { nothing(p) });
        assert_eq!(c.periods.len(), 1, "one note answers every period once");
        let rows: Vec<(&str, u64)> = c.periods[0].rows.iter().map(|r| (r.title.as_str(), r.grew / GB)).collect();
        assert_eq!(rows, vec![("Simulators", 25), ("Temporary files", 20), ("app", 15)]);
        assert_eq!(c.periods[0].grew, 60 * GB);
        assert_eq!((c.periods[0].rows[1].removable, c.periods[0].rows[1].findings.len()), (7 * GB, 1));
    }

    #[test]
    fn a_full_scan_fills_in_the_days_before_disko_took_notes() {
        let now = 20 * DAY;
        let folders = map(&[("/", 100), ("/private", 30), ("/private/tmp", 30)]);
        // 5 GB in the last day, 10 more two days ago.
        let fresh = |since: i64| {
            let b = if now - since > 2 * DAY { 15 * GB } else { 5 * GB };
            ["/", "/private", "/private/tmp"].iter().map(|p| (p.to_string(), b)).collect::<Vec<_>>()
        };
        let mut h = History::default();
        h.estimate(now, &folders, &fresh);
        h.note(now, folders.clone());
        let c = h.changes(now + HOUR, "/Users/a", &folders, &nothing);
        let got: Vec<(i64, u64, bool)> = c.periods.iter().map(|p| (p.days, p.grew / GB, p.estimated)).collect();
        assert_eq!(got, vec![(1, 5, true), (3, 15, true), (7, 15, true)]);
        // Once there's a measured note that old, it is used instead.
        h.estimate(now + 2 * DAY, &folders, &fresh);
        assert!(h.notes.iter().filter(|n| n.estimated).all(|n| n.at < now));
    }

    #[test]
    fn vague_names_come_with_their_parent() {
        assert_eq!(place("/Users/a", "/Users/a/Dev/app/target").0, "app › target");
        assert_eq!(place("/Users/a", "/Users/a/Dev/app").0, "app");
        assert_eq!(place("/Users/a", "/private/tmp").0, "Temporary files");
    }

    #[test]
    fn stays_small() {
        let mut h = History::default();
        for i in 0..24 * 60 {
            let t = i * HOUR;
            h.note_free(t, 1);
            assert!(!h.note_free(t + 60, 1), "once an hour");
            if h.wants_note(t) {
                h.note(t, map(&[("/", 1)]));
            }
        }
        assert!(h.free.len() <= 24 * 30 && h.notes.len() <= 8 + 14, "{} {}", h.free.len(), h.notes.len());
    }
}
