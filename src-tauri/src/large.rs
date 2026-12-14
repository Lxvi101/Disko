//! Large files: the biggest single files you own, from the scan's in-memory tree (no extra disk
//! walk). Your home folder plus /Users/Shared; ~/Library is left out (it's app data, sorted out on
//! the Apps and Clutter pages) except iCloud Drive and cloud folders, whose files can be
//! offloaded instead of removed. Never inside app bundles, libraries (Photos, Final Cut …), VM
//! bundles, `.git` or container engines' data.

use disko_core::TreeNode;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct LargeFile {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    /// Last modified (unix s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
    /// Last opened (unix s): the access time when it's newer than the modification time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened: Option<i64>,
    /// "video" | "audio" | "image" | "disk-image" | "archive" | "installer" | "model" | "document" | "other"
    pub kind: &'static str,
    /// In iCloud Drive or a cloud folder: it can be offloaded (kept in the cloud) instead.
    pub cloud: bool,
    /// The protected-path guard refuses to remove it.
    pub protected: bool,
}

/// Bundles that look like folders but are one thing to the user; never listed file by file.
const PACKAGES: &[&str] = &[
    "app", "photoslibrary", "photolibrary", "musiclibrary", "tvlibrary", "aplibrary", "imovielibrary", "theater", "fcpbundle", "fcpxbundle", "logicx", "band",
    "lrdata", "cocatalog", "xcarchive", "framework", "bundle", "plugin", "kext", "pvm", "utm", "vmwarevm", "vbox", "sparsebundle", "dtBase2", "mpkg", "pkg", "xcodeproj",
];

/// Folders whose files belong to a tool that manages them (removing one breaks it).
const TOOL_DIRS: &[&str] = &[".git", ".hg", ".svn", "node_modules", ".orbstack", ".docker", ".colima", ".lima", ".Trash", ".Spotlight-V100", ".fseventsd", ".DocumentRevisions-V100"];

/// Skip this folder (and everything in it)?
pub fn skip_dir(path: &str, name: &str, home: &str) -> bool {
    if TOOL_DIRS.contains(&name) {
        return true;
    }
    if let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) {
        if PACKAGES.iter().any(|p| p.eq_ignore_ascii_case(ext)) {
            return true;
        }
    }
    // ~/Library: only iCloud Drive and cloud folders.
    let lib = format!("{home}/Library");
    if path == lib {
        return false; // entered, but only its cloud folders below
    }
    if let Some(rest) = path.strip_prefix(&format!("{lib}/")) {
        let top = rest.split('/').next().unwrap_or(rest);
        return top != "Mobile Documents" && top != "CloudStorage";
    }
    false
}

pub fn kind_of(name: &str) -> &'static str {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "m4v" | "mkv" | "avi" | "webm" | "wmv" | "flv" | "mts" | "m2ts" | "mxf" | "braw" | "r3d" | "insv" | "lrv" => "video",
        "wav" | "aif" | "aiff" | "flac" | "mp3" | "m4a" | "caf" | "alac" | "ogg" => "audio",
        "psd" | "psb" | "tif" | "tiff" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "heic" | "exr" | "png" | "jpg" | "jpeg" => "image",
        "dmg" | "iso" | "img" | "sparseimage" | "vmdk" | "vdi" | "qcow2" | "vhd" | "vhdx" | "toast" => "disk-image",
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "lz4" | "cpgz" => "archive",
        "pkg" | "mpkg" | "xip" | "ipa" | "apk" | "exe" | "msi" => "installer",
        "gguf" | "safetensors" | "ckpt" | "pt" | "pth" | "onnx" | "mlmodel" | "bin" | "h5" => "model",
        "pdf" | "key" | "pages" | "numbers" | "docx" | "pptx" | "xlsx" | "indd" | "ai" | "sketch" | "fig" | "blend" | "c4d" | "aep" | "prproj" => "document",
        _ => "other",
    }
}

fn cloud(path: &str, home: &str) -> bool {
    path.starts_with(&format!("{home}/Library/Mobile Documents/")) || path.starts_with(&format!("{home}/Library/CloudStorage/"))
}

/// A tool's live database in one of its hidden folders (`~/.t3/userdata/statev2.sqlite`,
/// `~/.codex/thread_history_1.sqlite`): never a "large file" to throw away; the Agents page and
/// the tool's own cleanup handle those.
pub fn tool_database(path: &str, home: &str) -> bool {
    let Some(rest) = path.strip_prefix(&format!("{home}/")) else { return false };
    let hidden = rest.split('/').next().is_some_and(|top| top.starts_with('.'));
    let l = path.to_ascii_lowercase();
    hidden && [".sqlite", ".sqlite3", ".db", ".sqlitedb", ".realm", "-wal", "-shm", ".ldb", ".mdb"].iter().any(|e| l.ends_with(e))
}

/// Turn tree nodes into rows (access time read now; kept files dropped by the caller).
pub fn rows(nodes: Vec<TreeNode>, home: &str) -> Vec<LargeFile> {
    use std::os::unix::fs::MetadataExt;
    nodes
        .into_iter()
        .filter(|n| n.kind == "file" && !tool_database(&n.path, home))
        .map(|n| {
            let meta = std::fs::symlink_metadata(&n.path).ok();
            let modified = meta.as_ref().map(|m| m.mtime()).or(n.newest);
            let opened = meta.as_ref().map(|m| m.atime()).filter(|a| Some(*a) > modified);
            LargeFile {
                kind: kind_of(&n.name),
                cloud: cloud(&n.path, home),
                protected: disko_core::paths::is_protected(Path::new(&n.path)),
                name: n.name,
                bytes: n.bytes,
                modified,
                opened,
                path: n.path,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_what_isnt_yours_to_pick_apart() {
        let h = "/Users/x";
        assert!(skip_dir("/Users/x/Movies/Lib.fcpbundle", "Lib.fcpbundle", h));
        assert!(skip_dir("/Users/x/Pictures/Photos Library.photoslibrary", "Photos Library.photoslibrary", h));
        assert!(skip_dir("/Users/x/dev/app/.git", ".git", h));
        assert!(skip_dir("/Users/x/.orbstack", ".orbstack", h));
        assert!(skip_dir("/Users/x/Library/Containers", "Containers", h));
        assert!(skip_dir("/Users/x/Library/Application Support", "Application Support", h));
        assert!(!skip_dir("/Users/x/Library", "Library", h));
        assert!(!skip_dir("/Users/x/Library/Mobile Documents", "Mobile Documents", h));
        assert!(!skip_dir("/Users/x/Library/CloudStorage/GoogleDrive-a/My Drive", "My Drive", h));
        assert!(!skip_dir("/Users/x/Downloads", "Downloads", h));
        assert!(!skip_dir("/Users/x/.ollama", ".ollama", h));
        assert!(cloud("/Users/x/Library/Mobile Documents/com~apple~CloudDocs/a.mov", h));
        assert!(!cloud("/Users/x/Movies/a.mov", h));
    }

    #[test]
    fn tool_databases_stay_out() {
        assert!(tool_database("/Users/x/.t3/userdata/statev2.sqlite", "/Users/x"));
        assert!(tool_database("/Users/x/.codex/thread_history_1.sqlite", "/Users/x"));
        assert!(!tool_database("/Users/x/Documents/research.duckdb", "/Users/x"));
        assert!(!tool_database("/Users/x/Documents/app.sqlite", "/Users/x"));
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("Trip.MOV"), "video");
        assert_eq!(kind_of("macOS.dmg"), "disk-image");
        assert_eq!(kind_of("backup.tar.gz"), "archive");
        assert_eq!(kind_of("llama.gguf"), "model");
        assert_eq!(kind_of("Install.pkg"), "installer");
        assert_eq!(kind_of("notes"), "other");
    }
}
