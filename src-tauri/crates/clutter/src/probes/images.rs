//! Similar personal images, excluding application bundles, photo libraries and project assets.

use crate::finding::{make, FindingExt};
use crate::util::{children, du, is_dir, name_of, run, s};
use crate::Clutter;
use disko_core::{Action, Category, Finding, Safety};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ROOTS: &[(&str, u8)] = &[("Pictures", 5), ("Desktop", 3), ("Downloads", 3), ("Documents", 4)];
const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "tif", "tiff", "webp", "gif", "bmp",
];
const DISTANCE: u32 = 4;
static SCAN: Mutex<()> = Mutex::new(());

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    modified: i64,
    modified_nsec: i64,
    inode: u64,
    device: u64,
}

impl From<&fs::Metadata> for Stamp {
    fn from(meta: &fs::Metadata) -> Self {
        Self {
            bytes: meta.len(),
            modified: meta.mtime(),
            modified_nsec: meta.mtime_nsec(),
            inode: meta.ino(),
            device: meta.dev(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
    stamp: Stamp,
    hash: Option<u64>,
}

fn project(path: &Path) -> bool {
    [".git", "package.json", "Cargo.toml", "Package.swift", "project.pbxproj"]
        .iter()
        .any(|marker| path.join(marker).exists())
}

fn candidates(c: &Clutter) -> Vec<(PathBuf, Stamp)> {
    let mut paths = Vec::new();
    let mut dirs: Vec<_> = ROOTS
        .iter()
        .map(|(rel, depth)| (c.env.home.join(rel), *depth))
        .collect();
    let mut visited = 0;
    while let Some((dir, depth)) = dirs.pop() {
        if !is_dir(&dir) || project(&dir) {
            continue;
        }
        let mut entries = children(&dir);
        entries.sort();
        for path in entries {
            visited += 1;
            if paths.len() >= 6000 || visited > 100_000 {
                return paths;
            }
            let name = name_of(&path);
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if depth > 0 && path.extension().is_none() {
                    dirs.push((path, depth - 1));
                }
            } else if meta.is_file()
                && meta.len() >= 50 * 1024
                && path
                    .extension()
                    .is_some_and(|ext| EXTENSIONS.contains(&ext.to_string_lossy().to_ascii_lowercase().as_str()))
            {
                paths.push((path, Stamp::from(&meta)));
            }
        }
    }
    paths
}

/// Difference hash for the 9×8 BMP returned by sips.
fn difference_hash(bmp: &[u8]) -> Option<u64> {
    let int = |i| Some(u32::from_le_bytes(bmp.get(i..i + 4)?.try_into().ok()?));
    if bmp.get(..2)? != b"BM" || int(18)? != 9 || (int(22)? as i32).unsigned_abs() != 8 {
        return None;
    }
    let bpp = usize::from(u16::from_le_bytes(bmp.get(28..30)?.try_into().ok()?));
    if ![24, 32].contains(&bpp) {
        return None;
    }
    let offset = int(10)? as usize;
    let stride = (9 * bpp / 8).div_ceil(4) * 4;
    let mut hash = 0;
    for y in 0..8 {
        for x in 0..8 {
            let at = offset + y * stride + x * bpp / 8;
            let next = at + bpp / 8;
            let gray = |p| -> Option<u32> { Some(bmp.get(p..p + 3)?.iter().map(|&v| u32::from(v)).sum()) };
            if gray(at)? > gray(next)? {
                hash |= 1 << (y * 8 + x);
            }
        }
    }
    Some(hash)
}

fn thumbnail(c: &Clutter, path: &Path, output: &Path, budget: Duration) -> Option<u64> {
    let args = [
        "-s",
        "format",
        "bmp",
        "-z",
        "8",
        "9",
        path.to_str()?,
        "--out",
        output.to_str()?,
    ];
    run(Path::new("/usr/bin/sips"), &args, &c.env.home, budget)?;
    difference_hash(&fs::read(output).ok()?)
}

fn scratch() -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let token = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let path = std::env::temp_dir().join(format!("disko-preview-{}-{token}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path).ok()?;
    Some(path)
}

pub fn probe(c: &Clutter) -> Vec<Finding> {
    if !c.env.fda || !c.env.tools {
        return vec![];
    }
    let Ok(_lock) = SCAN.try_lock() else { return vec![] };
    let Some(temp) = scratch() else { return vec![] };
    let cache_path = disko_core::paths::cache_dir().join("similar-images.json");
    let previous: HashMap<PathBuf, Entry> = fs::read(&cache_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut previous = previous;
    let mut next = HashMap::new();
    let deadline = Instant::now() + Duration::from_secs(12);
    for (path, stamp) in candidates(c) {
        if let Some(old) = previous.remove(&path).filter(|old| old.stamp == stamp) {
            next.insert(path, old);
        } else if let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let out = temp.join("scan.bmp");
            let hash = thumbnail(c, &path, &out, left.min(Duration::from_secs(2)));
            let _ = fs::remove_file(out);
            if hash.is_some() || Instant::now() < deadline {
                next.insert(path, Entry { stamp, hash });
            }
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&next) {
        let staged = cache_path.with_extension(temp.file_name().unwrap_or_default());
        if let Ok(mut file) = fs::OpenOptions::new().write(true).create_new(true).open(&staged) {
            if file.write_all(&bytes).is_ok() {
                let _ = fs::rename(&staged, &cache_path);
            }
            let _ = fs::remove_file(staged);
        }
    }
    let _ = fs::remove_dir_all(temp);
    let mut hashes: Vec<_> = next
        .iter()
        .filter_map(|(p, e)| e.hash.map(|h| (p, h, e.stamp.bytes)))
        .collect();
    hashes.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(b.0)));
    let mut grouped = HashSet::new();
    let mut results = Vec::new();
    for (i, (reference, hash, _)) in hashes.iter().enumerate() {
        if grouped.contains(&i) {
            continue;
        }
        for (j, (path, candidate, _)) in hashes.iter().enumerate().skip(i + 1) {
            if grouped.contains(&j) || (hash ^ candidate).count_ones() > DISTANCE {
                continue;
            }
            grouped.insert(j);
            let mut finding = make(
                "forgotten.similar-image",
                Category::Forgotten,
                name_of(path),
                "box",
                vec![s(path)],
                du(path),
                Safety::Review,
                false,
                format!(
                    "Visually similar to {}. Compare both images before moving this one to the Trash.",
                    disko_core::paths::short(&s(reference))
                ),
            )
            .detail("Similar image");
            finding.action = Action::TrashSimilar {
                reference: s(reference),
            };
            results.push(finding);
        }
    }
    results
}

pub(crate) fn still_similar(c: &Clutter, path: &Path, reference: &Path) -> bool {
    if path == reference
        || [path, reference].into_iter().any(|p| {
            !ROOTS.iter().any(|(rel, _)| p.starts_with(c.env.home.join(rel)))
                || !fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
                || p.canonicalize().ok().as_deref() != Some(p)
        })
    {
        return false;
    }
    let Some(temp) = scratch() else { return false };
    let budget = Duration::from_secs(3);
    let a = thumbnail(c, path, &temp.join("candidate.bmp"), budget);
    let b = thumbnail(c, reference, &temp.join("reference.bmp"), budget);
    let _ = fs::remove_dir_all(temp);
    a.zip(b).is_some_and(|(a, b)| (a ^ b).count_ones() <= DISTANCE)
}
