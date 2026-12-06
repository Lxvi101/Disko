//! System storage that needs file-specific evidence or an owning tool.

use crate::finding::{make, FindingExt};
use crate::util::{
    child_dirs, children, du, du_all, exists, is_dir, mtime, name_of, now, plist_dict, plist_str, run, s, Size, DAY, MB,
};
use crate::Clutter;
use disko_core::{ops, Action, Category, Finding, Safety};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAIL_DOWNLOADS: &[&str] = &[
    "Library/Containers/com.apple.mail/Data/Library/Mail Downloads",
    "Library/Mail Downloads",
];
const BROKEN_PREFS: &str = "leftovers.damaged-preference";
pub(crate) const MAIL_RULE: &str = "cache.mail-downloads";
pub(crate) const CLOUD_RULE: &str = "extras.cloud-download";
pub(crate) const IMAGE_RULE: &str = "installers.disk-image";
const APP_STORE_RULE: &str = "cache.app-store-downloads";
const DARWIN_RULE: &str = "cache.darwin-user";

fn inspect(rule: &str, category: Category, title: &str, why: &str) -> Finding {
    let mut f = make(
        rule,
        category,
        title,
        "box",
        vec![],
        Size::default(),
        Safety::Review,
        false,
        why,
    );
    f.action = Action::Inspect;
    f
}

/// Require readable, unedited files throughout the attachment item. An unreadable or linked
/// entry can hide the only copy of an edit.
fn unedited(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.is_file() {
        return meta
            .created()
            .ok()
            .zip(meta.modified().ok())
            .is_some_and(|(created, modified)| {
                modified.duration_since(created).unwrap_or_default() <= Duration::from_secs(2)
            });
    }
    meta.is_dir()
        && fs::read_dir(path)
            .is_ok_and(|mut entries| entries.all(|entry| entry.is_ok_and(|entry| unedited(&entry.path()))))
}

pub fn mail(c: &Clutter) -> Vec<Finding> {
    if !c.env.fda {
        return vec![];
    }
    let busy = c.procs().named(&["Mail"]).is_some();
    let mut findings: Vec<Finding> = MAIL_DOWNLOADS
        .iter()
        .flat_map(|root| children(&c.env.home.join(root)))
        .filter_map(|path| {
            if name_of(&path).starts_with('.') || !unedited(&path) {
                return None;
            }
            let size = du(&path);
            (size.bytes > 0).then(|| {
                make(
                    MAIL_RULE,
                    Category::Cache,
                    name_of(&path),
                    "box",
                    vec![s(&path)],
                    size,
                    Safety::Review,
                    true,
                    "An opened Apple Mail attachment copy with no observed edits. The message's attachment stays.",
                )
                .detail("Mail download")
                .busy(busy.then(|| "Mail is open".into()))
            })
        })
        .collect();
    if is_dir(&c.env.home.join("Library/Mail")) {
        findings.push(inspect(
            "extras.mail-storage",
            Category::Extras,
            "Mail storage",
            "In Mail, use Erase Deleted Items for Mail Trash or change Download Attachments for the account.",
        ));
    }
    findings
}

fn damaged_preference(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) != Some("plist") {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() > 8 * MB {
        return false;
    }
    #[cfg(target_os = "macos")]
    if std::os::macos::fs::MetadataExt::st_flags(&meta) & 2 != 0 {
        return false;
    }
    fs::read(path).is_ok_and(|bytes| {
        plist::Value::from_reader(std::io::Cursor::new(bytes))
            .ok()
            .and_then(|value| value.into_dictionary())
            .is_none()
    })
}

pub fn preferences(c: &Clutter) -> Vec<Finding> {
    children(&c.env.home.join("Library/Preferences")).into_iter().filter(|path| damaged_preference(path))
        .map(|path| make(BROKEN_PREFS, Category::Leftovers, name_of(&path), "box", vec![s(&path)], du(&path),
            Safety::Review, false, "The file is readable but does not contain a valid preferences dictionary. Moving it to Trash may reset app settings."))
        .collect()
}

fn darwin_dir(c: &Clutter, key: &str) -> Option<PathBuf> {
    if !c.env.tools {
        return None;
    }
    let value = run(
        Path::new("/usr/bin/getconf"),
        &[key],
        &c.env.home,
        Duration::from_secs(2),
    )?;
    let path = Path::new(value.trim()).canonicalize().ok()?;
    path.starts_with("/private/var/folders").then_some(path)
}

fn app_store_cache_roots(c: &Clutter, darwin_cache: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![c.env.home.join("Library/Caches/com.apple.appstoreagent")];
    if let Some(cache) = darwin_cache {
        roots.extend(["com.apple.appstoreagent", "com.apple.AppStore"].map(|name| cache.join(name)));
    }
    roots
}

pub fn caches(c: &Clutter) -> Vec<Finding> {
    let cache = darwin_dir(c, "DARWIN_USER_CACHE_DIR");
    let temp = darwin_dir(c, "DARWIN_USER_TEMP_DIR");
    let mut out = Vec::new();
    let procs = c.procs();
    let app_store_busy = procs.named(&["App Store", "appstoreagent", "storedownloadd"]).is_some();
    for path in app_store_cache_roots(c, cache.as_deref()) {
        if !is_dir(&path) {
            continue;
        }
        let size = du(&path);
        if size.bytes >= MB {
            out.push(
                make(
                    APP_STORE_RULE,
                    Category::Cache,
                    "App Store download cache",
                    "box",
                    vec![s(&path)],
                    size,
                    Safety::Review,
                    true,
                    "Packages and staging data that the App Store can download again.",
                )
                .busy(app_store_busy.then(|| "The App Store is in use".into())),
            );
        }
    }
    let apps = c.apps();
    for (root, days) in [(cache, 7), (temp, 3)] {
        let Some(root) = root else { continue };
        for path in child_dirs(&root) {
            let name = name_of(&path);
            if name.starts_with("com.apple.") {
                continue;
            }
            let Some(app) = apps.get(&name) else { continue };
            let size = du(&path);
            if size.bytes < MB || size.newest.is_none_or(|t| t >= now() - days * DAY) {
                continue;
            }
            let busy = procs
                .app_running(&app.path)
                .map(|p| format!("{} is running", crate::procs::who(p)));
            out.push(make(DARWIN_RULE, Category::Cache, format!("{} system-managed cache", app.name),
                format!("app:{}", app.path.display()), vec![s(&path)], size, Safety::Review, true,
                format!("An app-owned folder under the current user's macOS cache or temporary directory, untouched for {days} days.")).busy(busy));
        }
    }
    out
}

fn snapshot_date(name: &str) -> Option<&str> {
    let date = name.strip_prefix("com.apple.TimeMachine.")?.strip_suffix(".local")?;
    (date.len() == 17
        && date.bytes().enumerate().all(|(i, b)| {
            if [4, 7, 10].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        }))
    .then_some(date)
}

pub fn snapshots(c: &Clutter) -> Vec<Finding> {
    if !c.env.tools {
        return vec![];
    }
    let Some(list) = run(
        Path::new("/usr/bin/tmutil"),
        &["listlocalsnapshots", "/"],
        &c.env.home,
        Duration::from_secs(4),
    ) else {
        return vec![];
    };
    list.lines().filter_map(|line| {
        let date = snapshot_date(line.trim())?;
        Some(make("extras.time-machine-snapshot", Category::Extras, format!("Time Machine snapshot {date}"), "clock", vec![],
            Size::default(), Safety::Review, false, "Removes local Time Machine restore points for this timestamp on mounted disks. Backups on the Time Machine drive stay.")
            .keyed(date).command(&["/usr/bin/tmutil", "deletelocalsnapshots", date], "Time Machine"))
    }).collect()
}

pub fn audits(c: &Clutter) -> Vec<Finding> {
    let mut out = vec![];
    for (path, rule, title, why) in [
        (
            "/System/Volumes/Data/.DocumentRevisions-V100",
            "extras.document-versions",
            "Saved document versions",
            "Use File › Revert To in the app that owns the document.",
        ),
        (
            "/Users/Deleted Users",
            "extras.deleted-users",
            "Deleted user archives",
            "Review the account archives in /Users/Deleted Users before removing them in Finder.",
        ),
        (
            "/Library/Caches",
            "extras.system-caches",
            "System-wide caches",
            "macOS and the owning apps manage these caches.",
        ),
        (
            "/Library/Logs",
            "extras.system-logs",
            "System-wide logs",
            "macOS rotates the live logs. Old rotated logs may appear as separate cleanup items.",
        ),
    ] {
        if exists(&c.env.sys(path)) {
            out.push(inspect(rule, Category::Extras, title, why));
        }
    }
    if c.env.fda && is_dir(&c.env.home.join("Pictures/Photos Library.photoslibrary")) {
        out.push(inspect(
            "extras.photos-library",
            Category::Extras,
            "Photos library duplicates",
            "Open Photos and use Utilities › Duplicates to merge copies while keeping their metadata.",
        ));
    }
    if c.env.tools {
        out.push(inspect(
            "extras.login-items",
            Category::Extras,
            "Login and background items",
            "Manage which apps can start in System Settings › General › Login Items & Extensions.",
        ));
    }
    for (app, model_root, why) in [
        (
            "Topaz Video",
            "models",
            "Use File › Neuroserver Model Manager in Topaz Video to review installed enhancements.",
        ),
        (
            "Topaz Photo",
            "neuroserver",
            "Topaz Photo may redownload models it needs. Keep the payloads while using the app.",
        ),
    ] {
        let models = c
            .env
            .sys("/Applications")
            .join(format!("{app}.app"))
            .join("Contents/Resources/models")
            .join(model_root);
        let folders = child_dirs(&models);
        if !folders.is_empty() {
            let mut finding = inspect(
                &format!("extras.{}.models", app.to_lowercase().replace(' ', "-")),
                Category::Extras,
                &format!("{app} model payloads"),
                why,
            );
            finding.bytes = du_all(&folders).bytes;
            out.push(finding);
        }
    }
    out
}

fn language_needed(name: &str, preferred: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    let base = |tag: &str| tag.split(['-', '_']).next().unwrap_or_default().to_owned();
    let code = match name.as_str() {
        "english" => "en",
        "german" => "de",
        "french" => "fr",
        "japanese" => "ja",
        "spanish" => "es",
        "italian" => "it",
        "dutch" => "nl",
        other => other,
    };
    ["base", "en"].contains(&base(code).as_str()) || preferred.iter().any(|tag| base(tag) == base(code))
}

fn foreign_slices(info: &str, native: &str) -> u64 {
    let mut total = 0u64;
    let mut other = false;
    let mut native_found = false;
    for line in info.lines().map(str::trim) {
        if let Some(arch) = line.strip_prefix("architecture ") {
            other = arch != native && !(native == "arm64" && arch == "arm64e");
            native_found |= !other;
        } else if other {
            if let Some(size) = line.strip_prefix("size ").and_then(|n| n.parse::<u64>().ok()) {
                total = total.saturating_add(size);
            }
        }
    }
    if native_found {
        total
    } else {
        0
    }
}

pub fn bundle_contents(c: &Clutter) -> Vec<Finding> {
    if !c.env.tools {
        return vec![];
    }
    let preferred: Vec<_> = run(
        Path::new("/usr/bin/defaults"),
        &["read", "-g", "AppleLanguages"],
        &c.env.home,
        Duration::from_secs(2),
    )
    .unwrap_or_default()
    .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_')
    .filter(|tag| tag.len() >= 2)
    .map(str::to_ascii_lowercase)
    .collect();
    let native = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut out = vec![];
    for app in &c.apps().list {
        if Instant::now() >= deadline {
            break;
        }
        if app.path.starts_with(c.env.sys("/System")) {
            continue;
        }
        let info = plist_dict(&app.path.join("Contents/Info.plist"));
        let mut app_languages = preferred.clone();
        if let Some(region) = info.as_ref().and_then(|d| plist_str(d, "CFBundleDevelopmentRegion")) {
            app_languages.push(region.to_ascii_lowercase());
        }
        let locales: Vec<_> = child_dirs(&app.path.join("Contents/Resources"))
            .into_iter()
            .filter(|p| {
                p.extension().is_some_and(|ext| ext == "lproj")
                    && p.file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|name| !language_needed(name, &app_languages))
            })
            .collect();
        let locale_bytes = if preferred.is_empty() {
            0
        } else {
            du_all(&locales).bytes
        };
        let arch_bytes = info
            .as_ref()
            .and_then(|p| plist_str(p, "CFBundleExecutable"))
            .filter(|name| !name.is_empty() && Path::new(name).file_name().is_some_and(|leaf| leaf == name.as_str()))
            .and_then(|name| {
                let path = app.path.join("Contents/MacOS").join(name);
                run(
                    Path::new("/usr/bin/lipo"),
                    &["-detailed_info", path.to_str()?],
                    &c.env.home,
                    Duration::from_secs(1),
                )
            })
            .map_or(0, |info| foreign_slices(&info, native));
        if locale_bytes + arch_bytes >= MB {
            let mut f = inspect("extras.app-bundle-contents", Category::Extras, &format!("{} app bundle contents", app.name),
                "Localizations and processor code are sealed inside signed apps. Check whether the developer offers a smaller build for this Mac.");
            f.bytes = locale_bytes + arch_bytes;
            f.icon = format!("app:{}", app.path.display());
            out.push(
                f.detail(format!("{} other localizations · main executable only", locales.len()))
                    .keyed(&s(&app.path)),
            );
        }
    }
    out
}

fn locally_downloaded(meta: &fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    if std::os::macos::fs::MetadataExt::st_flags(meta) & 0x4000_0000 != 0 {
        return false;
    }
    let cutoff = now() - 14 * DAY;
    meta.is_file() && meta.blocks() * 512 >= 20 * MB && meta.mtime() < cutoff && meta.atime() < cutoff
}

pub fn cloud(c: &Clutter) -> Vec<Finding> {
    if !c.env.fda || !c.env.tools {
        return vec![];
    }
    let start = Instant::now();
    let mut dirs = vec![
        c.env.home.join("Library/Mobile Documents"),
        c.env.home.join("Library/CloudStorage"),
    ];
    let mut candidates = vec![];
    let mut seen = 0;
    'walk: while let Some(dir) = dirs.pop() {
        if !is_dir(&dir) {
            continue;
        }
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 150_000 || start.elapsed() >= Duration::from_secs(8) {
                break 'walk;
            }
            let path = entry.path();
            let name = name_of(&path);
            if name.starts_with('.') || name.ends_with(".photoslibrary") {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                dirs.push(path);
            } else if locally_downloaded(&meta) {
                candidates.push((meta.blocks() * 512, meta.mtime(), path));
            }
        }
    }
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    candidates.into_iter().take(200).filter_map(|(bytes, modified, path)| {
        if start.elapsed() >= Duration::from_secs(10) || !ops::can_evict_cloud_download(&path) { return None; }
        let mut f = make(CLOUD_RULE, Category::Extras, name_of(&path), "box", vec![s(&path)],
            Size { bytes, files: 1, newest: Some(modified) }, Safety::Review, false,
            "The provider confirms an uploaded, conflict-free file. Remove its local download and keep the cloud copy.");
        f.action = Action::Evict;
        Some(f.detail("Cloud download"))
    }).collect()
}

fn mounted_images(c: &Clutter) -> Option<Vec<PathBuf>> {
    let info = run(
        Path::new("/usr/bin/hdiutil"),
        &["info", "-plist"],
        &c.env.home,
        Duration::from_secs(5),
    )?;
    let plist = plist::Value::from_reader(std::io::Cursor::new(info)).ok()?;
    plist
        .as_dictionary()?
        .get("images")?
        .as_array()?
        .iter()
        .map(|item| {
            let path = PathBuf::from(item.as_dictionary()?.get("image-path")?.as_string()?);
            Some(path.canonicalize().unwrap_or(path))
        })
        .collect()
}

fn image_type(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["dmg", "iso", "sparseimage", "sparsebundle", "cdr", "toast", "img"]
            .contains(&e.to_string_lossy().to_ascii_lowercase().as_str())
    })
}

pub fn disk_images(c: &Clutter) -> Vec<Finding> {
    if !c.env.fda || !c.env.tools {
        return vec![];
    }
    let Some(mounted) = mounted_images(c) else {
        return vec![];
    };
    let mut dirs = vec![("Documents", 3), ("Movies", 2), ("Downloads", 2), ("Desktop", 2)]
        .into_iter()
        .map(|(rel, depth)| (c.env.home.join(rel), depth, matches!(rel, "Downloads" | "Desktop")))
        .collect::<Vec<_>>();
    let mut out = vec![];
    while let Some((dir, depth, installers_already_scanned)) = dirs.pop() {
        if !is_dir(&dir) {
            continue;
        }
        for path in children(&dir) {
            let name = name_of(&path);
            if name.starts_with('.') || name.ends_with(".app") || name.ends_with(".photoslibrary") {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if (meta.is_file() || meta.is_dir() && name.ends_with(".sparsebundle")) && image_type(&path) {
                if installers_already_scanned
                    && (name.to_ascii_lowercase().ends_with(".dmg") || name.to_ascii_lowercase().ends_with(".iso"))
                {
                    continue;
                }
                if mtime(&path).is_some_and(|t| t < now() - 7 * DAY) && !mounted.contains(&path) {
                    out.push(make(
                        IMAGE_RULE,
                        Category::Installers,
                        name,
                        "box",
                        vec![s(&path)],
                        du(&path),
                        Safety::Review,
                        false,
                        "An unmounted disk image. Review its contents before removing it.",
                    ));
                }
            } else if depth > 0 && meta.is_dir() && path.extension().is_none() {
                dirs.push((path, depth - 1, installers_already_scanned));
            }
        }
    }
    out
}

pub(crate) fn recheck(c: &Clutter, f: &Finding, path: &Path) -> Result<(), &'static str> {
    if f.rule == MAIL_RULE
        && (!MAIL_DOWNLOADS
            .iter()
            .any(|root| path.parent() == Some(c.env.home.join(root).as_path()))
            || !unedited(path))
    {
        return Err("The Mail download may contain changes. It was kept.");
    }
    if f.rule == BROKEN_PREFS && !damaged_preference(path) {
        return Err("The preference file can no longer be identified as damaged.");
    }
    if (f.rule == IMAGE_RULE || f.rule == "installers.file")
        && image_type(path)
        && c.env.tools
        && mounted_images(c).is_none_or(|mounted| mounted.iter().any(|image| image == path))
    {
        return Err("The disk image is mounted or its mount status could not be verified.");
    }
    if f.rule == CLOUD_RULE && !fs::symlink_metadata(path).is_ok_and(|meta| locally_downloaded(&meta)) {
        return Err("The local download changed, was used recently, or no longer takes up space.");
    }
    if f.rule == APP_STORE_RULE
        && !app_store_cache_roots(c, darwin_dir(c, "DARWIN_USER_CACHE_DIR").as_deref())
            .iter()
            .any(|root| root == path)
    {
        return Err("The App Store staging path changed.");
    }
    if f.rule == DARWIN_RULE {
        let old = [("DARWIN_USER_CACHE_DIR", 7), ("DARWIN_USER_TEMP_DIR", 3)]
            .into_iter()
            .any(|(key, days)| {
                darwin_dir(c, key).is_some_and(|root| path.parent() == Some(root.as_path()))
                    && du(path).newest.is_some_and(|t| t < now() - days * DAY)
            });
        if !old || c.apps().get(&name_of(path)).is_none() {
            return Err("The app cache changed recently or can no longer be identified.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dated_time_machine_snapshots_are_offered() {
        assert_eq!(
            snapshot_date("com.apple.TimeMachine.2026-12-06-123645.local"),
            Some("2026-12-06-123645")
        );
        assert_eq!(snapshot_date("com.apple.os.update-66C4"), None);
        assert_eq!(snapshot_date("com.apple.TimeMachine.----12-06-12x645.local"), None);
    }

    #[test]
    fn architecture_audit_requires_a_native_slice() {
        assert_eq!(
            foreign_slices("architecture x86_64\nsize 100\narchitecture arm64\nsize 200", "arm64"),
            100
        );
        assert_eq!(foreign_slices("architecture x86_64\nsize 100", "arm64"), 0);
        assert!(language_needed("de_DE", &["de-CH".into()]));
        assert!(language_needed("Base", &[]));
    }
}
