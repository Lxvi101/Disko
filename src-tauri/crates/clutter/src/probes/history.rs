//! Download-list cleanup. SQLite history stores get a consistent backup before the download rows
//! are cleared. Browsing history and downloaded files are left in place.

use crate::finding::{make, FindingExt};
use crate::procs::Procs;
use crate::util::{children, du, is_dir, is_file, name_of, s, Size};
use crate::Clutter;
use disko_core::{ops, Action, Category, Finding, Safety};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CHROMIUM: &[(&str, &str)] = &[
    ("Google/Chrome", "Google Chrome"),
    ("BraveSoftware/Brave-Browser", "Brave Browser"),
    ("Microsoft Edge", "Microsoft Edge"),
    ("Arc/User Data", "Arc"),
    ("Vivaldi", "Vivaldi"),
    ("Chromium", "Chromium"),
];
pub(crate) const SAFARI_RULE: &str = "leftovers.safari-download-history";

struct History {
    path: PathBuf,
    title: String,
    browser: Option<&'static str>,
}

impl History {
    fn table(&self) -> &'static str {
        if self.browser.is_some() {
            "downloads"
        } else {
            "LSQuarantineEvent"
        }
    }
}

fn histories(c: &Clutter) -> Vec<History> {
    let path = c
        .env
        .home
        .join("Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2");
    let mut list = vec![History {
        path,
        title: "macOS download records".into(),
        browser: None,
    }];
    for (rel, browser) in CHROMIUM {
        let root = c.env.home.join("Library/Application Support").join(rel);
        for profile in children(&root) {
            let name = name_of(&profile);
            if is_dir(&profile) && (name == "Default" || name.starts_with("Profile ")) {
                list.push(History {
                    path: profile.join("History"),
                    title: format!("{browser} downloads · {name}"),
                    browser: Some(browser),
                });
            }
        }
    }
    list.retain(|h| is_file(&h.path) && h.path.canonicalize().ok().as_deref() == Some(h.path.as_path()));
    list
}

pub fn probe(c: &Clutter) -> Vec<Finding> {
    let procs = c.procs();
    let mut findings: Vec<Finding> = histories(c).into_iter().filter_map(|history| {
        let conn = Connection::open_with_flags(&history.path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        conn.busy_timeout(Duration::from_millis(100)).ok()?;
        let n: u64 = conn.query_row(&format!("SELECT COUNT(*) FROM {}", history.table()), [], |row| row.get(0)).ok()?;
        if n == 0 { return None; }
        let busy = history.browser.filter(|name| procs.named(&[name]).is_some()).map(|name| format!("{name} is open"));
        let mut f = make("leftovers.download-history", Category::Leftovers, history.title, "box", vec![s(&history.path)],
            Size::default(), Safety::Review, false, "Clears the download list after saving a database copy to Trash. Keeps the downloaded files and browsing history.")
            .detail(format!("{n} download records")).busy(busy);
        f.action = Action::ClearDownloads;
        Some(f)
    }).collect();
    let safari = c.env.home.join("Library/Safari/Downloads.plist");
    if c.env.fda && is_file(&safari) && safari_len(&safari).is_some_and(|n| n > 0) {
        findings.push(
            make(
                SAFARI_RULE,
                Category::Leftovers,
                "Safari download list",
                "box",
                vec![s(&safari)],
                du(&safari),
                Safety::Review,
                false,
                "Moves Safari's download list to Trash. Keeps the downloaded files and browsing history.",
            )
            .busy(procs.named(&["Safari"]).is_some().then(|| "Safari is open".into())),
        );
    }
    findings
}

pub(crate) fn safari_len(path: &Path) -> Option<usize> {
    let value = plist::Value::from_file(path).ok()?;
    Some(value.as_dictionary()?.get("DownloadHistory")?.as_array()?.len())
}

pub(crate) fn clear(c: &Clutter, path: &Path, procs: &Procs) -> Result<String, String> {
    let history = histories(c)
        .into_iter()
        .find(|h| h.path == path)
        .ok_or("Download history location changed.")?;
    if let Some(name) = history.browser {
        if procs.named(&[name]).is_some() {
            return Err(format!("Quit {name} first."));
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("disko-history-{}-{stamp}", std::process::id()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| e.to_string())?;
    let backup = dir.join(format!(
        "Disko backup {} {stamp}.sqlite",
        history.title.replace('/', "-")
    ));
    let result = clear_with(&history, &backup, |backup| ops::trash(backup).map(|p| s(&p)));
    let _ = fs::remove_dir_all(dir);
    result
}

fn clear_with(
    history: &History,
    backup: &Path,
    save: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<String, String> {
    let mut conn =
        Connection::open_with_flags(&history.path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(|e| e.to_string())?;
    conn.execute_batch("PRAGMA trusted_schema = OFF;")
        .map_err(|e| e.to_string())?;
    let version: u64 = conn
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    conn.execute(
        "VACUUM INTO ?1",
        [backup.to_str().ok_or("Unsupported backup file name.")?],
    )
    .map_err(|e| format!("Could not back up the download database: {e}"))?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let current: u64 = tx
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if current != version {
        return Err("The download database changed while it was being backed up.".into());
    }
    let saved = save(backup)?;
    if history.browser.is_some() {
        for table in ["downloads_url_chains", "downloads_slices"] {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name = ?1 AND type = 'table')",
                    [table],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if exists {
                tx.execute(&format!("DELETE FROM {table}"), [])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    tx.execute(&format!("DELETE FROM {}", history.table()), [])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_failure_keeps_records_and_success_only_clears_download_tables() {
        let dir = std::env::temp_dir().join(format!("disko-test-history-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let history = History {
            path: dir.join("History"),
            title: "Test browser".into(),
            browser: Some("Test"),
        };
        let conn = Connection::open(&history.path).unwrap();
        conn.execute_batch("CREATE TABLE urls(url); CREATE TABLE downloads(id); CREATE TABLE downloads_url_chains(id); INSERT INTO urls VALUES ('visited'); INSERT INTO downloads VALUES (1); INSERT INTO downloads_url_chains VALUES (1);").unwrap();
        let count = |c: &Connection, sql| c.query_row(sql, [], |row| row.get::<_, u64>(0)).unwrap();
        assert!(clear_with(&history, &dir.join("unsaved"), |_| Err("Trash unavailable".into())).is_err());
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM downloads"), 1);
        let backup = dir.join("backup");
        clear_with(&history, &backup, |path| Ok(s(path))).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM downloads"), 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM downloads_url_chains"), 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM urls"), 1);
        assert_eq!(
            count(&Connection::open(backup).unwrap(), "SELECT COUNT(*) FROM downloads"),
            1
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
