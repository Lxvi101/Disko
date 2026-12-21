//! What Disko moved to the Trash and is still there.
//!
//! macOS doesn't let an app without Full Disk Access list `~/.Trash`, only touch items whose path
//! it knows. Without this list Disko couldn't show, or empty, what it put there itself, and that
//! space would never come back.
//!
//! One JSON line per item, only ever appended, so the app and the MCP process can both write.
//! An item counts only while the very same file (inode) is at that path: the Trash reuses names.

use crate::Trashed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    to: String,
    dev: u64,
    ino: u64,
}

fn file(home: &Path) -> PathBuf {
    home.join("Library/Application Support/app.disko/trashed.jsonl")
}

pub fn record(home: &Path, items: &[Trashed]) {
    let trash = home.join(".Trash");
    let mut out = String::new();
    for t in items.iter().filter(|t| Path::new(&t.to).parent() == Some(trash.as_path())) {
        let Ok(m) = fs::symlink_metadata(&t.to) else { continue };
        if let Ok(line) = serde_json::to_string(&Entry { to: t.to.clone(), dev: m.dev(), ino: m.ino() }) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    if out.is_empty() {
        return;
    }
    let f = file(home);
    if let Some(d) = f.parent() {
        let _ = fs::create_dir_all(d);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(f) {
        let _ = f.write_all(out.as_bytes());
    }
}

/// Items Disko trashed that are still in the Trash.
pub fn items(home: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(file(home)) else { return vec![] };
    let trash = home.join(".Trash");
    // The latest entry for a path wins.
    let entries: BTreeMap<String, Entry> = text.lines().filter_map(|l| serde_json::from_str::<Entry>(l).ok()).map(|e| (e.to.clone(), e)).collect();
    let here: Vec<PathBuf> = entries
        .into_values()
        .filter(|e| Path::new(&e.to).parent() == Some(trash.as_path()))
        .filter(|e| fs::symlink_metadata(&e.to).is_ok_and(|m| (m.dev(), m.ino()) == (e.dev, e.ino)))
        .map(|e| PathBuf::from(e.to))
        .collect();
    if here.is_empty() && !text.is_empty() {
        let _ = fs::remove_file(file(home));
    }
    here
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_only_the_very_same_item() {
        let home = std::env::temp_dir().join(format!("disko-trashlog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".Trash")).unwrap();
        let t = |n: &str| {
            let to = home.join(".Trash").join(n);
            fs::write(&to, n).unwrap();
            Trashed { from: format!("/x/{n}"), to: to.to_string_lossy().into(), bytes: 1 }
        };
        let (a, b) = (t("a"), t("b"));
        let outside = Trashed { from: "/x/c".into(), to: home.join("c").to_string_lossy().into(), bytes: 1 };
        fs::write(home.join("c"), "c").unwrap();
        record(&home, &[a.clone(), b.clone(), outside]);
        assert_eq!(items(&home), vec![PathBuf::from(&a.to), PathBuf::from(&b.to)]);
        // Someone else's file took the name of ours: not ours to delete.
        fs::write(home.join("other"), "other").unwrap();
        fs::rename(home.join("other"), &a.to).unwrap();
        assert_eq!(items(&home), vec![PathBuf::from(&b.to)]);
        fs::remove_file(&b.to).unwrap();
        assert!(items(&home).is_empty());
        let _ = fs::remove_dir_all(&home);
    }
}
