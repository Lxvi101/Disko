//! Cloud storage that keeps local copies: iCloud Drive, Google Drive, Dropbox, OneDrive, Box
//! (everything in `~/Library/CloudStorage`), and the Photos library.
//!
//! "Offloading" removes only the local copy; the file stays in the cloud and downloads again
//! when opened (`disko_core::ops::offload`). It never deletes anything.
//!
//! What's local is read from the file system without downloading anything: files whose data
//! lives only in the cloud are APFS "dataless" (`SF_DATALESS`, no blocks), so local bytes are the
//! allocated blocks of the other files. Dataless folders are never listed (that would fetch them).

use crate::util::{name_of, s};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// `SF_DATALESS` from <sys/stat.h>: the file's content isn't on disk.
const SF_DATALESS: u32 = 0x4000_0000;

/// One cloud place (a provider account, or the Photos library).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudPlace {
    /// "icloud-drive" | "icloud-photos" | "cloudstorage:<folder name>"
    pub id: String,
    /// "icloud" | "photos" | "google-drive" | "dropbox" | "onedrive" | "box" | "cloud"
    pub provider: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub path: String,
    /// Bytes stored on this Mac (allocated).
    pub local_bytes: u64,
    /// Bytes that are only in the cloud right now (logical size of dataless files).
    pub cloud_bytes: u64,
    /// Files with a local copy.
    pub local_files: u64,
    /// Disko can offload its files itself. False for Photos (only Photos can).
    pub can_offload: bool,
    /// Fine print, only where it matters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Photos only: full-size originals stored on this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub originals_bytes: Option<u64>,
    /// The biggest downloaded folders and files, largest first.
    pub items: Vec<CloudItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    /// Bytes stored on this Mac.
    pub local_bytes: u64,
    pub local_files: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
}

/// Every cloud place on this Mac, largest local copy first.
pub fn places() -> Vec<CloudPlace> {
    places_in(&disko_core::paths::home())
}

pub fn places_in(home: &Path) -> Vec<CloudPlace> {
    let mut out = Vec::new();
    let icloud = home.join("Library/Mobile Documents");
    if icloud.is_dir() {
        let mut p = measure_place(&icloud, "icloud-drive", "icloud", "iCloud Drive", None);
        // App folders show under their app's name (`57T9237FN3~net~whatsapp~WhatsApp` → WhatsApp).
        for it in &mut p.items {
            if let Some(n) = it.path.strip_prefix(&format!("{}/", s(&icloud))) {
                let top = n.split('/').next().unwrap_or(n);
                if top == "com~apple~CloudDocs" {
                    continue;
                }
                let app = top.rsplit('~').next().unwrap_or(top);
                if n == top {
                    it.name = format!("{app} documents");
                }
            }
        }
        out.push(p);
    }
    let cs = home.join("Library/CloudStorage");
    for dir in crate::util::subdirs(&cs) {
        let folder = name_of(&dir);
        let (provider, title, account) = provider_of(&folder);
        out.push(measure_place(&dir, &format!("cloudstorage:{folder}"), provider, title, account));
    }
    for lib in photos_libraries(home) {
        out.push(photos(&lib));
    }
    out.retain(|p| p.local_bytes > 0 || p.cloud_bytes > 0 || p.provider != "icloud");
    out.sort_by(|a, b| b.local_bytes.cmp(&a.local_bytes));
    out
}

/// `GoogleDrive-me@gmail.com` → ("google-drive", "Google Drive", "me@gmail.com").
pub fn provider_of(folder: &str) -> (&'static str, &'static str, Option<String>) {
    let (head, account) = match folder.split_once('-') {
        Some((h, a)) => (h, Some(a.to_string()).filter(|a| !a.is_empty())),
        None => (folder, None),
    };
    let (id, title) = match head.to_ascii_lowercase().as_str() {
        "googledrive" => ("google-drive", "Google Drive"),
        "dropbox" => ("dropbox", "Dropbox"),
        "onedrive" => ("onedrive", "OneDrive"),
        "box" => ("box", "Box"),
        "pcloud" | "pclouddrive" => ("cloud", "pCloud"),
        "synologydrive" => ("cloud", "Synology Drive"),
        "nextcloud" => ("cloud", "Nextcloud"),
        // Unknown provider: name it by its folder.
        _ => return ("cloud", "Cloud folder", Some(folder.to_string())),
    };
    (id, title, account)
}

fn photos_libraries(home: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = crate::util::subdirs(&home.join("Pictures")).into_iter().filter(|p| p.extension().map(|e| e == "photoslibrary").unwrap_or(false)).collect();
    v.sort();
    v
}

fn photos(lib: &Path) -> CloudPlace {
    let originals = lib.join("originals");
    let (local, files, _) = local_usage(&originals);
    let total = disko_core::ops::allocated(lib);
    let name = lib.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Photos".into());
    CloudPlace {
        id: format!("icloud-photos:{}", s(lib)),
        provider: "photos".into(),
        title: if name == "Photos Library" { "iCloud Photos".into() } else { name },
        account: None,
        path: s(lib),
        local_bytes: total,
        cloud_bytes: 0,
        local_files: files,
        can_offload: false,
        note: Some("Only Photos can offload its originals: in Photos › Settings › iCloud, choose Optimize Mac Storage. Photos then keeps full-size originals in iCloud and smaller versions here.".into()),
        originals_bytes: Some(local),
        items: Vec::new(),
    }
}

/// Local bytes, local files and cloud-only bytes below `root`, without downloading anything.
pub fn local_usage(root: &Path) -> (u64, u64, u64) {
    let mut acc = Acc::default();
    walk(root, 0, &mut acc);
    (acc.local, acc.files, acc.cloud)
}

#[derive(Default)]
struct Acc {
    local: u64,
    files: u64,
    cloud: u64,
    /// Up to depth 4: path → (local bytes, local files, newest mtime, is_dir).
    nodes: HashMap<PathBuf, (u64, u64, i64, bool)>,
}

const DEPTH: usize = 4;

/// Returns this subtree's (local bytes, local files, newest mtime).
fn walk(p: &Path, depth: usize, acc: &mut Acc) -> (u64, u64, i64) {
    let Ok(m) = fs::symlink_metadata(p) else { return (0, 0, 0) };
    if m.file_type().is_symlink() {
        return (0, 0, 0);
    }
    let dataless = m.st_flags() & SF_DATALESS != 0;
    let mut sum = (0u64, 0u64, m.mtime());
    if m.is_dir() {
        if !dataless {
            if let Ok(rd) = fs::read_dir(p) {
                for e in rd.flatten() {
                    let (b, f, t) = walk(&e.path(), depth + 1, acc);
                    sum.0 += b;
                    sum.1 += f;
                    sum.2 = sum.2.max(t);
                }
            }
        }
    } else if dataless {
        acc.cloud += m.size();
    } else {
        let b = m.blocks() * 512;
        acc.local += b;
        acc.files += 1;
        sum = (b, 1, m.mtime());
    }
    if depth > 0 && depth <= DEPTH && sum.0 > 0 {
        acc.nodes.insert(p.to_path_buf(), (sum.0, sum.1, sum.2, m.is_dir()));
    }
    sum
}

fn measure_place(root: &Path, id: &str, provider: &str, title: &str, account: Option<String>) -> CloudPlace {
    let mut acc = Acc::default();
    walk(root, 0, &mut acc);
    let items = peel(root, &acc.nodes, 24);
    CloudPlace {
        id: id.into(),
        provider: provider.into(),
        title: title.into(),
        account,
        path: s(root),
        local_bytes: acc.local,
        cloud_bytes: acc.cloud,
        local_files: acc.files,
        can_offload: true,
        note: None,
        originals_bytes: None,
        items,
    }
}

/// The biggest downloaded things below `root`: start with its children and keep opening the
/// biggest folder while one child holds most of it (so "My Drive" opens into its folders).
fn peel(root: &Path, nodes: &HashMap<PathBuf, (u64, u64, i64, bool)>, limit: usize) -> Vec<CloudItem> {
    let kids = |p: &Path| -> Vec<PathBuf> { nodes.keys().filter(|k| k.parent() == Some(p)).cloned().collect() };
    let mut frontier = kids(root);
    let mut out: Vec<PathBuf> = Vec::new();
    let mut guard = 0;
    while !frontier.is_empty() && guard < 200 {
        guard += 1;
        frontier.sort_by(|a, b| nodes[b].0.cmp(&nodes[a].0));
        let top = frontier.remove(0);
        let (bytes, _, _, is_dir) = nodes[&top];
        let children = if is_dir { kids(&top) } else { Vec::new() };
        // Only a dominant subfolder opens a folder up; a folder of files stays one item.
        let biggest = children.iter().filter(|c| nodes[*c].3).map(|c| nodes[c].0).max().unwrap_or(0);
        if is_dir && !children.is_empty() && (biggest as f64) > bytes as f64 * 0.6 && out.len() + frontier.len() < limit * 2 {
            frontier.extend(children);
        } else {
            out.push(top);
        }
        if out.len() >= limit {
            break;
        }
    }
    out.extend(frontier);
    let mut items: Vec<CloudItem> = out
        .into_iter()
        .map(|p| {
            let (b, f, t, d) = nodes[&p];
            CloudItem { name: name_of(&p), path: s(&p), is_dir: d, local_bytes: b, local_files: f, modified: Some(t).filter(|t| *t > 0) }
        })
        .collect();
    items.sort_by(|a, b| b.local_bytes.cmp(&a.local_bytes));
    items.truncate(limit);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers() {
        assert_eq!(provider_of("GoogleDrive-me@gmail.com"), ("google-drive", "Google Drive", Some("me@gmail.com".into())));
        assert_eq!(provider_of("Dropbox"), ("dropbox", "Dropbox", None));
        assert_eq!(provider_of("OneDrive-Personal"), ("onedrive", "OneDrive", Some("Personal".into())));
        assert_eq!(provider_of("WeirdSync"), ("cloud", "Cloud folder", Some("WeirdSync".into())));
    }

    #[test]
    fn measures_and_peels() {
        let home = crate::util::test_dir("cloud");
        let drive = home.join("Library/CloudStorage/GoogleDrive-a@b.c/My Drive");
        fs::create_dir_all(drive.join("Videos/2024")).unwrap();
        fs::create_dir_all(drive.join("Docs")).unwrap();
        fs::write(drive.join("Videos/2024/trip.mov"), vec![7u8; 3 << 20]).unwrap();
        fs::write(drive.join("Videos/2024/b.mov"), vec![7u8; 2 << 20]).unwrap();
        fs::write(drive.join("Docs/a.pdf"), vec![7u8; 64 << 10]).unwrap();
        let ps = places_in(&home);
        let g = ps.iter().find(|p| p.provider == "google-drive").expect("google drive");
        assert_eq!(g.account.as_deref(), Some("a@b.c"));
        assert_eq!(g.local_files, 3);
        assert!(g.local_bytes >= 5 << 20);
        assert!(g.can_offload);
        // "My Drive" holds everything, "Videos" most of it: both open up.
        assert_eq!(g.items[0].name, "2024");
        assert!(g.items.iter().any(|i| i.name == "Docs"));
        let _ = fs::remove_dir_all(&home);
    }
}
