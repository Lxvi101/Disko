//! The only ways Disko removes files. Everything (UI, routines, MCP) goes through here, so the
//! protected-path guard can't be skipped.

use crate::paths::is_protected;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Allocated bytes of a path (recursive, no symlink following, hard links counted once per call).
pub fn allocated(path: &Path) -> u64 {
    fn walk(p: &Path, seen: &mut std::collections::HashSet<(u64, u64)>) -> u64 {
        let Ok(m) = fs::symlink_metadata(p) else { return 0 };
        if m.nlink() > 1 && !m.is_dir() && !seen.insert((m.dev(), m.ino())) {
            return 0;
        }
        let mut total = m.blocks() * 512;
        if m.is_dir() {
            if let Ok(rd) = fs::read_dir(p) {
                for e in rd.flatten() {
                    total += walk(&e.path(), seen);
                }
            }
        }
        total
    }
    walk(path, &mut Default::default())
}

fn guard(path: &Path) -> Result<(), String> {
    let real = crate::paths::resolved(path);
    if is_protected(path) || real.as_deref().map(is_protected).unwrap_or(false) {
        return Err(format!("{} is protected; Disko never removes it.", path.display()));
    }
    if fs::symlink_metadata(path).is_err() {
        return Err("Already gone.".into());
    }
    Ok(())
}

/// Delete permanently. Symlinks are removed, never followed.
pub fn delete(path: &Path) -> Result<(), String> {
    guard(path)?;
    delete_entry(path)
}

fn delete_entry(path: &Path) -> Result<(), String> {
    let m = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let r = if m.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    r.map_err(|e| e.to_string())
}

/// Empty a direct item from the current user's Trash on an actual mounted volume.
/// The generic /Volumes protection remains in place for every other removal.
pub fn delete_volume_trash_item(path: &Path) -> Result<(), String> {
    let uid = unsafe { libc::getuid() };
    let parts: Vec<_> = path.strip_prefix("/Volumes").map_err(|_| "Outside mounted volumes.")?.components().collect();
    let [std::path::Component::Normal(volume), std::path::Component::Normal(trash), std::path::Component::Normal(owner), std::path::Component::Normal(_)] = parts.as_slice() else {
        return Err("Not a direct item in a mounted volume's Trash.".into());
    };
    if *trash != ".Trashes" || *owner != uid.to_string().as_str() {
        return Err("Not in the current user's Trash.".into());
    }
    let mount = Path::new("/Volumes").join(volume);
    let parent = path.parent().ok_or("Trash folder missing.")?;
    let mount_info = fs::symlink_metadata(&mount).map_err(|e| e.to_string())?;
    let parent_info = fs::symlink_metadata(parent).map_err(|e| e.to_string())?;
    let contents_info = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !mount_info.is_dir() || mount_info.dev() == fs::metadata("/Volumes").map_err(|e| e.to_string())?.dev()
        || !parent_info.is_dir() || parent_info.uid() != uid || parent_info.dev() != mount_info.dev()
        || contents_info.dev() != mount_info.dev() || parent.canonicalize().ok().as_deref() != Some(parent)
    {
        return Err("The Trash folder's volume or owner changed.".into());
    }
    fn remove_same_volume(path: &Path, dev: u64) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if meta.dev() != dev {
            return Err("A different volume is mounted inside this Trash item.".into());
        }
        if !meta.is_dir() {
            return fs::remove_file(path).map_err(|e| e.to_string());
        }
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            remove_same_volume(&entry.map_err(|e| e.to_string())?.path(), dev)?;
        }
        fs::remove_dir(path).map_err(|e| e.to_string())
    }
    remove_same_volume(path, mount_info.dev())
}

/// Move to the user's Trash (Finder's "Put Back" works). Returns where it ended up.
pub fn trash(path: &Path) -> Result<PathBuf, String> {
    guard(path)?;
    trash_native(path)
}

/// Safari's downloads list is the only file in its protected profile that Disko can trash.
pub fn trash_safari_downloads(path: &Path) -> Result<PathBuf, String> {
    if path != crate::paths::home().join("Library/Safari/Downloads.plist")
        || path.canonicalize().ok().as_deref() != Some(path)
        || !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
    {
        return Err("Not the current user's Safari downloads list.".into());
    }
    trash_native(path)
}

/// Check a local cloud file using Foundation. An absent provider answer is not confirmation.
#[cfg(target_os = "macos")]
fn uploaded_cloud_url(path: &Path) -> Result<objc2::rc::Retained<objc2_foundation::NSURL>, String> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLResourceKey, NSURLUbiquitousItemHasUnresolvedConflictsKey, NSURLUbiquitousItemIsUploadedKey};
    let home = crate::paths::home();
    let in_cloud = ["Library/Mobile Documents", "Library/CloudStorage"].iter()
        .any(|root| path.starts_with(home.join(root)));
    if !in_cloud || path.canonicalize().ok().as_deref() != Some(path) {
        return Err("File is outside the cloud folders or reached through a link.".into());
    }
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.blocks() == 0 || std::os::macos::fs::MetadataExt::st_flags(&meta) & 0x4000_0000 != 0 {
        return Err("File has no local download.".into());
    }
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().ok_or("Unsupported file name.")?));
        let value = |key: &NSURLResourceKey| {
            let mut out = None;
            // Both resource keys return NSNumber when the provider supplies a value.
            unsafe { url.getResourceValue_forKey_error(&mut out, key) }.ok()?;
            Some(out?.downcast::<NSNumber>().ok()?.boolValue())
        };
        let uploaded = value(unsafe { NSURLUbiquitousItemIsUploadedKey });
        let conflicts = value(unsafe { NSURLUbiquitousItemHasUnresolvedConflictsKey });
        if uploaded == Some(true) && conflicts == Some(false) {
            Ok(url)
        } else {
            Err("The provider didn't confirm a complete, conflict-free cloud copy.".into())
        }
    })
}

pub fn can_evict_cloud_download(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    { uploaded_cloud_url(path).is_ok() }
    #[cfg(not(target_os = "macos"))]
    { let _ = path; false }
}

/// Eviction drops file contents through the provider while the item stays in Finder.
pub fn evict_cloud_download(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let url = uploaded_cloud_url(path)?;
        objc2::rc::autoreleasepool(|_| objc2_foundation::NSFileManager::defaultManager()
            .evictUbiquitousItemAtURL_error(&url)
            .map_err(|e| e.localizedDescription().to_string()))
    }
    #[cfg(not(target_os = "macos"))]
    { let _ = path; Err("Cloud eviction is only supported on macOS.".into()) }
}

#[cfg(target_os = "macos")]
fn trash_native(path: &Path) -> Result<PathBuf, String> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let s = NSString::from_str(&path.to_string_lossy());
    let url = NSURL::fileURLWithPath(&s);
    let fm = NSFileManager::defaultManager();
    let mut out: Option<Retained<NSURL>> = None;
    let res = fm.trashItemAtURL_resultingItemURL_error(&url, Some(&mut out));
    match res {
        Ok(()) => {
            let to = out.and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string())).unwrap_or_default();
            Ok(to)
        }
        Err(e) => Err(e.localizedDescription().to_string()),
    }
}

#[cfg(not(target_os = "macos"))]
fn trash_native(_path: &Path) -> Result<PathBuf, String> {
    Err("Trash is only supported on macOS".into())
}

/// Undo a trash: move `trashed` back to `original` if nothing took its place meanwhile.
pub fn put_back(trashed: &Path, original: &Path) -> Result<(), String> {
    if fs::symlink_metadata(original).is_ok() {
        return Err(format!("Something new is at {} already.", original.display()));
    }
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::rename(trashed, original).map_err(|e| e.to_string())
}

/// `SF_DATALESS` from <sys/stat.h>: the file's content lives only in the cloud.
pub const SF_DATALESS: u32 = 0x4000_0000;

/// Is `path` something Disko may offload: strictly inside iCloud Drive (`~/Library/Mobile
/// Documents/<container>/…`) or a cloud provider's folder (`~/Library/CloudStorage/<account>/…`),
/// also after resolving symlinks. The provider folders themselves are not offloadable.
pub fn offloadable(path: &Path) -> bool {
    use std::path::Component;
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return false;
    }
    let h = crate::paths::home();
    let roots = [h.join("Library/Mobile Documents"), h.join("Library/CloudStorage")];
    let inside = |p: &Path| roots.iter().any(|r| p.strip_prefix(r).map(|rest| rest.components().count() >= 1).unwrap_or(false));
    let real = crate::paths::resolved(path);
    inside(path) && real.as_deref().map(inside).unwrap_or(false)
}

/// Remove the local copy of a cloud file or folder; it stays in the cloud and downloads again
/// when opened. Nothing is deleted. Returns how many files were offloaded; errors per file.
/// Files not uploaded yet are refused by the provider and stay.
pub fn offload(path: &Path) -> Result<(u64, Vec<(String, String)>), String> {
    if !offloadable(path) {
        return Err(format!("{} isn't in iCloud Drive or a cloud folder.", path.display()));
    }
    let m = fs::symlink_metadata(path).map_err(|_| "Already gone.".to_string())?;
    if m.file_type().is_symlink() {
        return Err("That's a link; offload what it points to.".into());
    }
    // The whole item first (one request for a folder), then every file still local.
    let _ = evict_native(path);
    let mut done = 0u64;
    let mut failed = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if m.file_type().is_symlink() || dataless(&m) {
            continue;
        }
        if m.is_dir() {
            stack.extend(fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()));
        } else if m.blocks() > 0 {
            match evict_native(&p) {
                Ok(()) => done += 1,
                Err(e) => failed.push((p.to_string_lossy().to_string(), e)),
            }
        } else {
            done += 1;
        }
    }
    Ok((done, failed))
}

fn dataless(m: &fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt as _;
        m.st_flags() & SF_DATALESS != 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = m;
        false
    }
}

#[cfg(target_os = "macos")]
fn evict_native(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager().evictUbiquitousItemAtURL_error(&url).map_err(|e| e.localizedDescription().to_string())
}

#[cfg(not(target_os = "macos"))]
fn evict_native(_path: &Path) -> Result<(), String> {
    Err("Offloading is only supported on macOS".into())
}

/// Run a tool's own cleanup command. Returns combined output on failure.
pub fn run_command(argv: &[String]) -> Result<(), String> {
    let (prog, args) = argv.split_first().ok_or("Empty command")?;
    let out = std::process::Command::new(prog)
        .args(args)
        .env("PATH", format!("/opt/homebrew/bin:/usr/local/bin:{}/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin", crate::paths::home().display()))
        .output()
        .map_err(|e| format!("{}: {}", prog, e))?;
    if out.status.success() {
        Ok(())
    } else {
        let mut msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if msg.is_empty() {
            msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }
        Err(msg.lines().last().unwrap_or("Command failed").to_string())
    }
}

/// Delete root-owned paths with one administrator prompt (macOS authorization dialog).
pub fn delete_as_admin(paths: &[PathBuf]) -> Result<(), String> {
    for p in paths {
        if is_protected(p) || crate::paths::resolved(p).as_deref().map(is_protected).unwrap_or(false) {
            return Err(format!("{} is protected; Disko never removes it.", p.display()));
        }
    }
    let quoted: Vec<String> = paths.iter().map(|p| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))).collect();
    let shell = format!("/bin/rm -rf -- {}", quoted.join(" "));
    let script = format!("do shell script \"{}\" with administrator privileges", shell.replace('\\', "\\\\").replace('"', "\\\""));
    let out = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_protected() {
        assert!(delete(Path::new("/")).is_err());
        assert!(delete(&crate::paths::home()).is_err());
        assert!(delete(&crate::paths::home().join("Documents")).is_err());
        assert!(trash(Path::new("/System/Library")).is_err());
        let h = crate::paths::home();
        assert!(crate::paths::is_protected(&h.join("Desktop/../.ssh")));
        assert!(crate::paths::is_protected(&h.join(".SSH")));
        assert!(crate::paths::is_protected(&h.join("library/Mobile Documents/com~apple~CloudDocs")));
        assert!(crate::paths::is_protected(Path::new("/etc/hosts")));
        assert!(crate::paths::is_protected(&h.join("dev/app/.git/objects")));
        assert!(crate::paths::is_protected(&h.join(".aws/credentials")));
        assert!(!crate::paths::is_protected(&h.join("dev/app/node_modules")));
        assert!(!crate::paths::is_protected(&h.join("Library/Caches/com.foo")));
        // /tmp resolves to /private/tmp: a file inside is fine, the folder itself is not.
        assert!(trash(Path::new("/tmp")).is_err());
    }

    #[test]
    fn delete_and_trash_roundtrip() {
        let dir = std::env::temp_dir().join(format!("disko-core-test-{}", std::process::id()));
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/b/f"), vec![1u8; 10_000]).unwrap();
        assert!(allocated(&dir) >= 10_000);
        delete(&dir.join("a")).unwrap();
        assert!(!dir.join("a").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn offload_only_inside_cloud_folders() {
        let h = crate::paths::home();
        assert!(!offloadable(&h.join("Documents/a.mov")));
        assert!(!offloadable(&h.join("Library/Mobile Documents")));
        assert!(!offloadable(&h.join("Library/CloudStorage")));
        assert!(!offloadable(&h.join("Library/CloudStorage/../Caches/x")));
        assert!(!offloadable(Path::new("relative/x")));
        if h.join("Library/Mobile Documents").is_dir() {
            assert!(offloadable(&h.join("Library/Mobile Documents/com~apple~CloudDocs")));
        }
        assert!(offload(&h.join("Documents/x")).is_err());
    }

    #[test]
    fn ids_are_order_independent() {
        let a = crate::finding_id("r", &["/x".into(), "/y".into()]);
        let b = crate::finding_id("r", &["/y".into(), "/x".into()]);
        assert_eq!(a, b);
        assert!(a.starts_with("r:"));
    }
}
