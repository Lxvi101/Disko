//! Codex (~/.codex). Sessions are rollout files `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`
//! (and `archived_sessions/`, sometimes `.jsonl.zst`), plus `generated_images/<id>/` and
//! `attachments/<id>/`. Titles and working folders come from the newest `state_N.sqlite`
//! (threads table, read-only) and `session_index.jsonl`; files the database doesn't know are
//! read directly (the `session_meta` first line has the cwd). `worktrees/<name>/` are Codex's
//! own checkouts. `thread_history_N.sqlite` holds every thread's turns and items (Codex's main
//! store since paginated history): its per-thread share counts as the session's `db_bytes`.
//!
//! Threads are deleted the Codex way (`codex delete --force <id>`): Codex removes the rollout,
//! the database rows and the index entries together, and gives the space back. Threads whose
//! rollout file was removed some other way still have rows there; they're "left behind".

use super::{git, t3::Names, Found, Raw, SessionEnv};
use crate::util::{self, clean_title, name_of};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct Row {
    cwd: Option<String>,
    title: Option<String>,
    created: Option<i64>,
    updated: Option<i64>,
    archived: bool,
    /// Spawned by another thread (subagent, guardian): deleted with its parent, not listed.
    child: bool,
}

/// Codex's command line, when installed (its own standalone install first).
pub fn codex_bin(home: &Path) -> Option<PathBuf> {
    [home.join(".codex/packages/standalone/current/bin/codex"), home.join(".local/bin/codex"), PathBuf::from("/opt/homebrew/bin/codex"), PathBuf::from("/usr/local/bin/codex")]
        .into_iter()
        .find(|p| p.is_file())
}

/// Is a Codex process writing this thread right now? Codex holds an exclusive lock on
/// `thread-writer-locks/<id>.lock` while it does. Tested without waiting and released at once.
pub fn writer_active(root: &Path, id: &str) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(f) = std::fs::File::open(root.join("thread-writer-locks").join(format!("{id}.lock"))) else { return false };
    let fd = f.as_raw_fd();
    // SAFETY: flock on a file descriptor we own; released right away.
    let got = unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) } == 0;
    if got {
        unsafe { libc::flock(fd, libc::LOCK_UN) };
    }
    !got
}

/// Bytes each thread takes in `thread_history_N.sqlite` (items + turns). One grouped read of
/// the whole database (seconds on a big one), cached for 10 minutes.
fn history_bytes(root: &Path) -> HashMap<String, u64> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static CACHE: OnceLock<Mutex<Option<(PathBuf, Instant, HashMap<String, u64>)>>> = OnceLock::new();
    let Some(db) = newest_db(root, "thread_history_") else { return HashMap::new() };
    let cache = CACHE.get_or_init(Default::default);
    if let Some((p, at, m)) = cache.lock().unwrap().as_ref() {
        if *p == db && at.elapsed() < Duration::from_secs(600) {
            return m.clone();
        }
    }
    let mut out: HashMap<String, u64> = HashMap::new();
    if let Some(c) = util::open_ro(&db) {
        for (table, col) in [("thread_items", "item_json"), ("thread_turns", "*")] {
            let sql = if col == "*" {
                // Turns are small; count rows at a nominal size rather than parse their columns.
                format!("SELECT thread_id, COUNT(*) * 512 FROM {table} GROUP BY thread_id")
            } else {
                format!("SELECT thread_id, SUM(LENGTH({col})) FROM {table} GROUP BY thread_id")
            };
            let Ok(mut st) = c.prepare(&sql) else { continue };
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1).unwrap_or(0))));
            for (id, b) in rows.into_iter().flatten().flatten() {
                *out.entry(id).or_default() += b.max(0) as u64;
            }
        }
    }
    *cache.lock().unwrap() = Some((db, Instant::now(), out.clone()));
    out
}

fn newest_db(root: &Path, prefix: &str) -> Option<PathBuf> {
    let mut v: Vec<(u32, PathBuf)> = util::children(root)
        .into_iter()
        .filter_map(|p| {
            let n = name_of(&p);
            let num = n.strip_prefix(prefix)?.strip_suffix(".sqlite")?.parse().ok()?;
            Some((num, p))
        })
        .collect();
    v.sort();
    v.pop().map(|(_, p)| p)
}

fn load_rows(root: &Path) -> HashMap<String, Row> {
    let mut out = HashMap::new();
    let Some(c) = newest_db(root, "state_").and_then(|p| util::open_ro(&p)) else { return out };
    // Newer Codex versions have `name`, `archived` and `source`; older ones may not.
    let cols: Vec<String> = c.prepare("PRAGMA table_info(threads)").and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).map(|r| r.flatten().collect())).unwrap_or_default();
    let has = |c: &str| cols.iter().any(|x| x == c);
    let sql = format!(
        "SELECT id, cwd, {}, first_user_message, created_at, updated_at, {}, {} FROM threads",
        if has("name") { "COALESCE(NULLIF(name, ''), title)" } else { "title" },
        if has("archived") { "archived" } else { "0" },
        if has("source") { "source" } else { "''" },
    );
    let Ok(mut st) = c.prepare(&sql) else { return out };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3).unwrap_or(None),
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<i64>>(6).unwrap_or(None),
            r.get::<_, Option<String>>(7).unwrap_or(None),
        ))
    });
    for (id, cwd, title, first, created, updated, archived, source) in rows.into_iter().flatten().flatten() {
        let title = title.filter(|t| !t.trim().is_empty()).or(first);
        let child = source.as_deref().is_some_and(|s| s.contains("subagent"));
        out.insert(id, Row { cwd: cwd.filter(|c| !c.is_empty()), title, created: created.map(util::secs), updated: updated.map(util::secs), archived: archived.unwrap_or(0) != 0, child });
    }
    out
}

fn index_titles(root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(t) = std::fs::read(root.join("session_index.jsonl")) else { return out };
    for v in util::json_lines(&t) {
        if let (Some(id), Some(name)) = (v["id"].as_str(), v["thread_name"].as_str()) {
            out.insert(id.to_string(), name.to_string());
        }
    }
    out
}

/// Session id from "rollout-2026-11-03T23-31-51-<uuid>.jsonl[.zst]".
pub(crate) fn rollout_id(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".zst").unwrap_or(name);
    let stem = stem.strip_suffix(".jsonl")?;
    if !stem.starts_with("rollout-") || stem.len() < 36 {
        return None;
    }
    let id = &stem[stem.len() - 36..];
    (id.as_bytes()[8] == b'-' && id.as_bytes()[13] == b'-').then(|| id.to_string())
}

fn rollouts(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    for p in util::children(dir) {
        if p.is_dir() {
            if depth > 0 {
                rollouts(&p, depth - 1, out);
            }
        } else if rollout_id(&name_of(&p)).is_some() {
            out.push(p);
        }
    }
}

pub fn find(env: &SessionEnv, names: &Names) -> Found {
    let root = env.home.join(".codex");
    let mut found = Found { roots: vec![root.clone()], ..Default::default() };
    if !root.is_dir() {
        return found;
    }
    let rows = load_rows(&root);
    let titles = index_titles(&root);
    let mut files = Vec::new();
    rollouts(&root.join("sessions"), 3, &mut files);
    rollouts(&root.join("archived_sessions"), 3, &mut files);

    let mut by_id: HashMap<String, Raw> = HashMap::new();
    for f in files {
        let id = rollout_id(&name_of(&f)).unwrap();
        let archived = f.starts_with(root.join("archived_sessions"));
        let e = by_id.entry(id.clone()).or_insert_with(|| {
            let row = rows.get(&id);
            let mut cwd = row.and_then(|r| r.cwd.clone());
            if cwd.is_none() && !name_of(&f).ends_with(".zst") {
                cwd = util::raw_string_field(&util::head(&f, 256 * 1024), "cwd");
            }
            let title = titles.get(&id).cloned().or_else(|| row.and_then(|r| r.title.clone())).and_then(|t| clean_title(&t, 120));
            Raw {
                id: id.clone(),
                title,
                project: cwd.map(PathBuf::from),
                started: row.and_then(|r| r.created),
                last_used: row.and_then(|r| r.updated),
                kind: "session",
                warning: archived.then(|| "Archived in Codex".to_string()),
                ..Default::default()
            }
        });
        e.paths.push(f);
    }
    // Threads Codex still lists whose rollout file is already gone: their history is still in
    // Codex's database (and maybe images). Left behind; `codex delete` clears them.
    for (id, row) in &rows {
        if row.child || by_id.contains_key(id) {
            continue;
        }
        by_id.insert(
            id.clone(),
            Raw {
                id: id.clone(),
                title: row.title.as_deref().and_then(|t| clean_title(t, 120)),
                project: row.cwd.clone().map(PathBuf::from),
                started: row.created,
                last_used: row.updated,
                kind: "session",
                left_behind: Some("Its transcript is already gone; Codex still keeps its history".into()),
                ..Default::default()
            },
        );
    }
    for dir in ["generated_images", "attachments"] {
        for p in util::subdirs(&root.join(dir)) {
            if let Some(r) = by_id.get_mut(&name_of(&p)) {
                r.paths.push(p);
            }
        }
    }
    let history = history_bytes(&root);
    let native = codex_bin(&env.home).map(|_| "Deleted in Codex".to_string());
    for r in by_id.values_mut() {
        if r.title.is_none() {
            r.title = r.project.as_ref().and_then(|p| names.folders.get(p).cloned());
        }
        let row = rows.get(&r.id);
        if row.is_some_and(|x| x.archived) && r.warning.is_none() {
            r.warning = Some("Archived in Codex".into());
        }
        // Only threads Codex knows can be deleted through Codex.
        if row.is_some() {
            r.db_bytes = history.get(&r.id).copied().unwrap_or(0);
            r.native = native.clone();
        }
        if writer_active(&root, &r.id) {
            r.busy = Some("Running in Codex".into());
        } else if r.last_used.is_some_and(|t| env.now - t < 120) {
            r.busy = Some("Active a moment ago".into());
        }
    }
    // Subagent threads aren't listed (Codex deletes them with their parent), but their rollout
    // files are: fold them out when the parent is known.
    by_id.retain(|id, _| !rows.get(id).is_some_and(|r| r.child));
    found.sessions = by_id.into_values().collect();

    // Codex's own worktrees: worktrees/<name>/<repo checkout>.
    for wt in util::subdirs(&root.join("worktrees")) {
        let checkout = util::subdirs(&wt).into_iter().find(|c| util::exists(&c.join(".git")));
        let repo = checkout.as_ref().and_then(|c| git::main_repo(c));
        let warning = match (&checkout, env.git) {
            (Some(c), true) => git::warning(c),
            _ => None,
        };
        found.sessions.push(Raw {
            id: crate::util::s(&wt),
            title: Some(name_of(&wt)),
            project: repo.or_else(|| checkout.clone()),
            last_used: crate::size::own_mtime(&wt),
            paths: vec![wt],
            kind: "worktree",
            warning,
            ..Default::default()
        });
    }

    let mut shared: Vec<(String, PathBuf, bool, String)> = Vec::new();
    if let Some(p) = newest_db(&root, "thread_history_") {
        shared.push(("Thread history".into(), p, false, "Every Codex thread's turns and items, shared by all threads. Deleting a thread (here or in Codex) shrinks it; archiving doesn't.".into()));
        found.db_label = Some("Thread history".into());
    }
    if let Some(p) = newest_db(&root, "logs_") {
        shared.push(("Log database".into(), p, false, "Codex's logs. Managed by Codex.".into()));
    }
    if let Some(p) = newest_db(&root, "state_") {
        shared.push(("Thread list database".into(), p, false, "Codex's list of threads. Managed by Codex.".into()));
    }
    shared.extend([
        ("Packages".into(), root.join("packages"), false, "Runtimes Codex installed for its tools.".into()),
        ("Plugins".into(), root.join("plugins"), false, "Installed Codex plugins.".into()),
        ("Cache".into(), root.join("cache"), true, "Regrows.".into()),
        ("Temporary files".into(), root.join(".tmp"), true, "Codex's scratch space between runs.".into()),
        ("Computer use".into(), root.join("computer-use"), false, "Codex's computer-use helper.".into()),
    ]);
    found.shared = shared;
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rollouts_titles_images_and_worktrees() {
        let home = util::test_dir("codex");
        let root = home.join(".codex");
        let day = root.join("sessions/2026/11/03");
        fs::create_dir_all(&day).unwrap();
        let a = "01a1a38a-49bb-7ab2-850d-40e5c3e1dcfd";
        let b = "01a1a185-992e-72c3-8e68-db19db5e3411";
        let meta_b = serde_json::json!({"timestamp":"2026-11-03T22:31:54.976Z","type":"session_meta","payload":{"id":b,"cwd":"/Users/x/Proj","base_instructions":{"text":"long"}}});
        fs::write(day.join(format!("rollout-2026-11-03T23-31-51-{a}.jsonl")), vec![b'x'; 30_000]).unwrap();
        fs::write(day.join(format!("rollout-2026-11-03T14-07-29-{b}.jsonl")), meta_b.to_string()).unwrap();
        fs::create_dir_all(root.join("archived_sessions")).unwrap();
        fs::write(root.join("archived_sessions/rollout-2026-09-23T13-47-27-01a0ce17-951e-7fd1-b090-a5f0bd2bc1b1.jsonl.zst"), b"z").unwrap();
        fs::create_dir_all(root.join("generated_images").join(a)).unwrap();
        fs::write(root.join("generated_images").join(a).join("img.png"), vec![1u8; 4000]).unwrap();
        fs::write(root.join("session_index.jsonl"), serde_json::json!({"id":a,"thread_name":"Update models"}).to_string() + "\n").unwrap();
        fs::write(root.join("auth.json"), b"{}").unwrap();
        let c = rusqlite::Connection::open(root.join("state_5.sqlite")).unwrap();
        c.execute_batch("CREATE TABLE threads(id TEXT, cwd TEXT, title TEXT, first_user_message TEXT, created_at INTEGER, updated_at INTEGER);").unwrap();
        c.execute("INSERT INTO threads VALUES(?1,'/Users/x/Other','db title','hi',1794824809,1794830606)", [a]).unwrap();
        drop(c);
        fs::create_dir_all(root.join("worktrees/followup/Repo")).unwrap();

        let env = SessionEnv { git: false, ..SessionEnv::fixture(&home) };
        let f = find(&env, &Names::default());
        let sa = f.sessions.iter().find(|s| s.id == a).unwrap();
        assert_eq!(sa.title.as_deref(), Some("Update models"));
        assert_eq!(sa.project.as_deref(), Some(Path::new("/Users/x/Other")));
        assert_eq!(sa.started, Some(1794824809));
        assert_eq!(sa.paths.len(), 2);
        let sb = f.sessions.iter().find(|s| s.id == b).unwrap();
        assert_eq!(sb.project.as_deref(), Some(Path::new("/Users/x/Proj")));
        assert!(f.sessions.iter().any(|s| s.warning.as_deref() == Some("Archived in Codex")));
        assert!(f.sessions.iter().any(|s| s.kind == "worktree" && s.title.as_deref() == Some("followup")));
        assert!(!f.sessions.iter().flat_map(|s| &s.paths).any(|p| p.ends_with("auth.json")));
        assert_eq!(rollout_id("rollout-x.jsonl"), None);
        fs::remove_dir_all(&home).unwrap();
    }
}
