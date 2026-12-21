//! Where the space on the boot volume went, including what a file walk can't see: other APFS
//! volumes in the container (Preboot, Recovery, VM, Update …), local snapshots, purgeable space,
//! unreadable folders and the rest.
//!
//! `diskutil` is run at most once a minute (cached), with a 5 s timeout.

use disko_core::{HiddenSpace, VolumeInfo};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Default, Debug)]
pub struct Apfs {
    pub name: String,
    /// Other volumes in the same container: (role, name, bytes in use).
    pub others: Vec<(String, String, u64)>,
    pub snapshots: usize,
    /// A Time Machine backup is running: its snapshot keeps everything deleted since it started.
    pub backup: bool,
    /// Deleted files apps still have open: (app, bytes on this disk), biggest first.
    pub held: Vec<(String, u64)>,
}

#[derive(Default)]
pub struct Cache {
    at: Option<Instant>,
    root: String,
    apfs: Apfs,
}

impl Cache {
    pub fn apfs(&mut self, root: &str) -> Apfs {
        if self.root != root || self.at.map(|t| t.elapsed() > Duration::from_secs(60)).unwrap_or(true) {
            self.apfs = probe_apfs(root);
            self.apfs.held = held(root);
            self.at = Some(Instant::now());
            self.root = root.to_string();
        }
        self.apfs.clone()
    }
}

/// (total, free, device id "disk3s5") for the volume holding `path`.
pub fn statfs(path: &str) -> Option<(u64, u64, String)> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let bs = s.f_bsize as u64;
    let from = unsafe { std::ffi::CStr::from_ptr(s.f_mntfromname.as_ptr()) }.to_string_lossy().into_owned();
    Some((s.f_blocks * bs, s.f_bavail * bs, from.trim_start_matches("/dev/").to_string()))
}

/// Run a command with a timeout, returning stdout.
pub fn run(argv: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let mut child = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let buf = reader.join().ok()?;
                return st.success().then_some(buf);
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn probe_apfs(root: &str) -> Apfs {
    let mut a = Apfs::default();
    // The walked volumes: the one holding the root, and on the boot disk the data volume too.
    let mut walked: Vec<String> = Vec::new();
    if let Some((_, _, dev)) = statfs(root) {
        walked.push(dev);
    }
    if root == "/" {
        if let Some((_, _, dev)) = statfs("/System/Volumes/Data") {
            walked.push(dev);
        }
    }
    // "disk3s1s1" (sealed system snapshot) belongs to volume "disk3s1".
    let is_walked = |id: &str| walked.iter().any(|w| w == id || w.strip_prefix(id).map(|r| r.starts_with('s')).unwrap_or(false));
    let Some(out) = run(&["/usr/sbin/diskutil", "apfs", "list", "-plist"], Duration::from_secs(5)) else { return a };
    let Ok(v) = plist::Value::from_reader(std::io::Cursor::new(out)) else { return a };
    let containers = v.as_dictionary().and_then(|d| d.get("Containers")).and_then(|c| c.as_array()).cloned().unwrap_or_default();
    let mut data_dev = None;
    for c in containers {
        let Some(vols) = c.as_dictionary().and_then(|d| d.get("Volumes")).and_then(|v| v.as_array()) else { continue };
        let id = |v: &plist::Value| v.as_dictionary().and_then(|d| d.get("DeviceIdentifier")).and_then(|x| x.as_string()).unwrap_or("").to_string();
        if !vols.iter().any(|v| is_walked(&id(v))) {
            continue;
        }
        for v in vols {
            let Some(d) = v.as_dictionary() else { continue };
            let dev = id(v);
            let name = d.get("Name").and_then(|x| x.as_string()).unwrap_or("").to_string();
            let role = d.get("Roles").and_then(|r| r.as_array()).and_then(|r| r.first()).and_then(|r| r.as_string()).unwrap_or("").to_string();
            let used = d.get("CapacityInUse").and_then(|x| x.as_unsigned_integer()).unwrap_or(0);
            if is_walked(&dev) {
                if role == "Data" || (data_dev.is_none() && role != "System") {
                    data_dev = Some(dev.clone());
                }
                if role == "System" || a.name.is_empty() {
                    a.name = name.trim_end_matches(" - Data").to_string();
                }
            } else {
                a.others.push((role, name, used));
            }
        }
        break;
    }
    if let Some(dev) = data_dev {
        if let Some(out) = run(&["/usr/sbin/diskutil", "apfs", "listSnapshots", "-plist", &dev], Duration::from_secs(5)) {
            if let Ok(v) = plist::Value::from_reader(std::io::Cursor::new(out)) {
                a.snapshots = v.as_dictionary().and_then(|d| d.get("Snapshots")).and_then(|s| s.as_array()).map(|s| s.len()).unwrap_or(0);
            }
        }
        if a.snapshots > 0 {
            a.backup = run(&["/usr/bin/tmutil", "status"], Duration::from_secs(4)).is_some_and(|o| String::from_utf8_lossy(&o).contains("Running = 1;"));
        }
    }
    a
}

/// Deleted files that running apps still have open: no folder lists them, and their space comes back
/// only when the app closes them. Counted by what they occupy, not their size: a cloud service
/// keeps many huge ones that hold nothing. Other users' processes can't be asked.
fn held(root: &str) -> Vec<(String, u64)> {
    use std::os::unix::fs::MetadataExt;
    // <sys/proc_info.h>
    const LIST_FDS: i32 = 1;
    const FD_VNODE_INFO: i32 = 1;
    const VNODE: u32 = 1;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Fd {
        fd: i32,
        kind: u32,
    }
    #[repr(C)]
    struct Vnode {
        _file: [u64; 3],
        dev: u32,
        mode: u16,
        nlink: u16,
        ino: u64,
        _owner: [u32; 2],
        _times: [i64; 8],
        _size: i64,
        blocks: i64,
        _rest: [u64; 6],
    }
    const _: () = assert!(std::mem::size_of::<Vnode>() == 176);
    let devs: Vec<u32> = [root, "/System/Volumes/Data"].iter().take(if root == "/" { 2 } else { 1 }).filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.dev() as u32).collect();
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize;
    let mut pids = vec![0i32; n + 64];
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) }.max(0) as usize;
    pids.truncate(n);
    let mut seen = std::collections::HashSet::new();
    let mut by_app: std::collections::HashMap<String, u64> = Default::default();
    for pid in pids {
        let size = unsafe { libc::proc_pidinfo(pid, LIST_FDS, 0, std::ptr::null_mut(), 0) };
        if size <= 0 {
            continue;
        }
        let mut fds = vec![Fd { fd: 0, kind: 0 }; size as usize / 8 + 16];
        let got = unsafe { libc::proc_pidinfo(pid, LIST_FDS, 0, fds.as_mut_ptr().cast(), (fds.len() * 8) as i32) };
        fds.truncate(got.max(0) as usize / 8);
        let mut bytes = 0;
        for f in fds.iter().filter(|f| f.kind == VNODE) {
            let mut v: Vnode = unsafe { std::mem::zeroed() };
            let want = std::mem::size_of::<Vnode>() as i32;
            if unsafe { libc::proc_pidfdinfo(pid, f.fd, FD_VNODE_INFO, (&mut v as *mut Vnode).cast(), want) } != want {
                continue;
            }
            let regular = v.mode & libc::S_IFMT == libc::S_IFREG;
            if regular && v.nlink == 0 && devs.contains(&v.dev) && seen.insert((v.dev, v.ino)) {
                bytes += v.blocks.max(0) as u64 * 512;
            }
        }
        if bytes > 0 {
            // `proc_name` cuts names at 31 characters.
            let mut path = [0u8; 4096];
            let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) }.max(0) as usize;
            let path = String::from_utf8_lossy(&path[..len]);
            let name = path.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("Another process");
            *by_app.entry(name.to_string()).or_default() += bytes;
        }
    }
    let mut v: Vec<_> = by_app.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

fn gb(b: u64) -> String {
    if b >= 1_000_000_000 {
        format!("{:.1} GB", b as f64 / 1e9)
    } else {
        format!("{} MB", b / 1_000_000)
    }
}

/// Asking for "available for important usage" makes macOS's CacheDelete measure every purgeable
/// cache on the volume (dozens of queries, logged each time). It changes slowly; ask at most every 30 s.
fn important_available_cached(root: &str) -> Option<u64> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(String, Instant, Option<u64>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((r, at, v)) = last.as_ref() {
        if r == root && at.elapsed() < Duration::from_secs(30) {
            return *v;
        }
    }
    let v = crate::ffi::important_available(root);
    *last = Some((root.to_string(), Instant::now(), v));
    v
}

/// Put the pieces together. `scanned` = bytes the walk found; `unreadable` = folders it couldn't
/// read; `fda` = whether Disko has Full Disk Access.
pub fn info(root: &str, apfs: &Apfs, scanned: u64, unreadable: u64, fda: bool) -> VolumeInfo {
    let (total, free, _) = statfs(root).unwrap_or((0, 0, String::new()));
    let used = total.saturating_sub(free);
    let purgeable = important_available_cached(root).map(|a| a.saturating_sub(free)).unwrap_or(0);
    let mut hidden = Vec::new();
    let mut gap = used.saturating_sub(scanned);

    let vm: u64 = apfs.others.iter().filter(|o| o.0 == "VM").map(|o| o.2).sum();
    let sys: Vec<&(String, String, u64)> = apfs.others.iter().filter(|o| o.0 != "VM" && o.2 > 0).collect();
    let sys_bytes: u64 = sys.iter().map(|o| o.2).sum();
    if sys_bytes > 0 {
        let parts: Vec<String> = sys.iter().filter(|o| o.2 >= 10_000_000).map(|o| format!("{} {}", if o.0.is_empty() { &o.1 } else { &o.0 }, gb(o.2))).collect();
        hidden.push(HiddenSpace {
            kind: "system".into(),
            label: "macOS support volumes".into(),
            bytes: sys_bytes,
            why: format!("{}. macOS manages these; they aren't files you can see.", parts.join(", ")),
        });
        gap = gap.saturating_sub(sys_bytes);
    }
    if vm > 0 {
        hidden.push(HiddenSpace { kind: "vm".into(), label: "Swap and sleep image".into(), bytes: vm, why: "Memory macOS swapped to disk. It shrinks after a restart.".into() });
        gap = gap.saturating_sub(vm);
    }
    let held: u64 = apfs.held.iter().map(|h| h.1).sum();
    if held >= 50_000_000 && gap > 0 {
        let b = held.min(gap);
        let apps: Vec<String> = apfs.held.iter().take(3).map(|(n, b)| format!("{n} {}", gb(*b))).collect();
        hidden.push(HiddenSpace {
            kind: "held".into(),
            label: "Deleted files apps still have open".into(),
            bytes: b,
            why: format!("{}. The space comes back when you quit the app, or restart.", apps.join(", ")),
        });
        gap -= b;
    }
    // With a snapshot, what no file accounts for can't be told apart from unreadable folders.
    let kept = if apfs.backup {
        "A Time Machine backup is running. Everything deleted since it started keeps its space until it finishes."
    } else {
        "Snapshots keep deleted files until macOS removes them, within a day or when the disk fills up."
    };
    if purgeable > 0 && gap > 0 {
        let b = purgeable.min(gap);
        let (kind, label) = if apfs.snapshots > 0 {
            ("snapshots", format!("{} local snapshot{} and purgeable space", apfs.snapshots, if apfs.snapshots == 1 { "" } else { "s" }))
        } else {
            ("purgeable", "Purgeable space".to_string())
        };
        hidden.push(HiddenSpace { kind: kind.into(), label, bytes: b, why: format!("Time Machine snapshots and caches macOS frees by itself when space runs low.{}", if apfs.backup { " A backup is running: what you deleted since it started is in here until it finishes." } else { "" }) });
        gap -= b;
    } else if apfs.snapshots > 0 {
        hidden.push(HiddenSpace {
            kind: "snapshots".into(),
            label: format!("{} local snapshot{}", apfs.snapshots, if apfs.snapshots == 1 { "" } else { "s" }),
            bytes: gap,
            why: format!("{kept} (Estimate: space no file accounts for.)"),
        });
        gap = 0;
    }
    if unreadable > 0 && apfs.snapshots > 0 && gap > 0 {
        hidden.push(HiddenSpace {
            kind: "unreadable".into(),
            label: format!("Deleted files in snapshots, and {} folder{} Disko couldn't read", unreadable, if unreadable == 1 { "" } else { "s" }),
            bytes: gap,
            why: format!("{kept}{} (Estimate, includes file system overhead.)", if fda { "" } else { " Give Disko Full Disk Access to see inside the folders." }),
        });
        gap = 0;
    } else if unreadable > 0 {
        hidden.push(HiddenSpace {
            kind: "unreadable".into(),
            label: format!("{} folder{} Disko couldn't read", unreadable, if unreadable == 1 { "" } else { "s" }),
            bytes: gap,
            why: if fda { "Protected by macOS or owned by another user (estimate, includes file system overhead).".into() } else { "Give Disko Full Disk Access to see inside (estimate, includes file system overhead).".into() },
        });
        gap = 0;
    }
    if gap > 0 {
        hidden.push(HiddenSpace { kind: "other".into(), label: "Everything else".into(), bytes: gap, why: "File system overhead, cloud folders Disko doesn't scan, and changes since the scan.".into() });
    }
    VolumeInfo { name: if apfs.name.is_empty() { "Macintosh HD".into() } else { apfs.name.clone() }, total, used, free, purgeable, scanned, hidden }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_adds_up() {
        let apfs = Apfs { name: "Mac".into(), others: vec![("Preboot".into(), "Preboot".into(), 5_000_000_000), ("VM".into(), "VM".into(), 2_000_000_000)], snapshots: 0, ..Default::default() };
        let v = info("/", &apfs, 1_000_000, 3, true);
        assert!(v.total > 0 && v.used > 0);
        let hidden: u64 = v.hidden.iter().map(|h| h.bytes).sum();
        // Every byte of used is either scanned or explained (unless scanned exceeds used).
        assert_eq!(hidden + v.scanned, v.used.max(v.scanned + 7_000_000_000));
        assert!(v.hidden.iter().any(|h| h.kind == "unreadable"));
    }

    #[test]
    fn deleted_but_open_files_are_found() {
        use std::io::Write;
        let p = std::env::temp_dir().join(format!("disko-held-{}", std::process::id()));
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(&vec![7u8; 3_000_000]).unwrap();
        // A sparse one is big but occupies next to nothing.
        let q = p.with_extension("sparse");
        let g = std::fs::File::create(&q).unwrap();
        g.set_len(5_000_000_000).unwrap();
        f.sync_all().unwrap();
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_file(&q).unwrap();
        let mine = |v: Vec<(String, u64)>| v.into_iter().filter(|h| h.0.starts_with("disko_engine")).map(|h| h.1).sum::<u64>();
        let b = mine(held("/"));
        assert!((3_000_000..1_000_000_000).contains(&b), "{b}");
        drop((f, g));
        assert!(mine(held("/")) < b);
    }

    #[test]
    fn a_running_backup_is_named() {
        let apfs = Apfs { snapshots: 1, backup: true, held: vec![("Example".into(), 60_000_000)], ..Default::default() };
        let v = info("/", &apfs, 1_000_000, 3, true);
        assert_eq!(v.hidden.iter().map(|h| h.bytes).sum::<u64>() + v.scanned, v.used);
        assert!(v.hidden.iter().any(|h| h.kind == "held" && h.why.contains("Example 60 MB")));
        assert!(v.hidden.iter().any(|h| h.why.contains("backup is running") && h.label.contains("snapshot")));
    }
}
