//! What deleting something really gives back.
//!
//! "Allocated size" isn't it: APFS clones (`cp -c`, Bun, pnpm, Cargo, Finder's Duplicate) and hard
//! links share their blocks, and those stay in use for as long as one other copy exists. A cloned
//! `node_modules` can show 176 MB and give back nothing.
//!
//! Add every path of one removal to the same [`Reclaim`]: when all the copies go together, their
//! data counts (once).

use crate::bulk::{self, Kind, Listing, EF_MAY_SHARE_BLOCKS, EF_SHARES_ALL_BLOCKS};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Copies of the same data met so far.
#[derive(Clone, Copy, Default, Debug)]
struct Family {
    seen: u32,
    /// How many exist on the volume (the most any member reported).
    total: u32,
    alloc: u64,
    /// Blocks only one member uses, which come back even if the others stay.
    private: u64,
}

#[derive(Default, Debug)]
pub struct Reclaim {
    plain: u64,
    shown: u64,
    /// By (device, clone id).
    clones: HashMap<(u64, u64), Family>,
    /// By (device, inode).
    links: HashMap<(u64, u64), Family>,
}

impl Reclaim {
    pub fn of<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Reclaim {
        let mut r = Reclaim::default();
        for p in paths {
            r.add(p.as_ref());
        }
        r
    }

    /// Count `path` and everything below it. Symlinks aren't followed, other volumes are skipped.
    /// Call it before deleting.
    pub fn add(&mut self, path: &Path) {
        let Ok(m) = fs::symlink_metadata(path) else { return };
        let dev = m.dev();
        if !m.is_dir() {
            let clone = (m.is_file() && m.blocks() > 0).then(|| ext_attrs(path)).flatten().unwrap_or_default();
            self.file(dev, m.ino(), m.nlink() as u32, m.blocks() * 512, clone, || path.to_path_buf());
            return;
        }
        // One system call per batch of entries, not several per file: this looks at whole package
        // stores and build folders.
        let mut l = Listing::default();
        let mut dirs = vec![path.to_path_buf()];
        while let Some(d) = dirs.pop() {
            if bulk::list(&d, &mut l).is_err() {
                continue;
            }
            for e in &l.ents {
                if e.err != 0 || e.mount || e.dev as u32 != dev as u32 {
                    continue;
                }
                match e.kind {
                    Kind::Dir => dirs.push(d.join(l.name(e))),
                    _ => self.file(dev, e.ino, e.nlink, e.alloc, Stream { id: e.clone_id, flags: e.ext_flags, copies: e.clones }, || d.join(l.name(e))),
                }
            }
        }
    }

    fn file(&mut self, dev: u64, ino: u64, nlink: u32, alloc: u64, c: Stream, path: impl Fn() -> PathBuf) {
        if nlink > 1 {
            let f = self.links.entry((dev, ino)).or_default();
            if f.seen == 0 {
                self.shown += alloc;
            }
            f.seen += 1;
            f.total = f.total.max(nlink);
            f.alloc = f.alloc.max(alloc);
            return;
        }
        self.shown += alloc;
        if alloc == 0 || c.id == 0 || c.flags & (EF_MAY_SHARE_BLOCKS | EF_SHARES_ALL_BLOCKS) == 0 {
            self.plain += alloc;
            return;
        }
        // A full clone has no blocks of its own. Otherwise ask, which makes the kernel walk the
        // file's extents: only for the few files that share some.
        let private = if c.flags & EF_SHARES_ALL_BLOCKS != 0 { 0 } else { private_bytes(&path()).unwrap_or(alloc) };
        let f = self.clones.entry((dev, c.id)).or_default();
        f.seen += 1;
        f.total = f.total.max(c.copies);
        f.alloc = f.alloc.max(alloc);
        f.private += private.min(alloc);
    }

    pub fn merge(&mut self, o: Reclaim) {
        self.plain += o.plain;
        self.shown += o.shown;
        for (mine, theirs) in [(&mut self.clones, o.clones), (&mut self.links, o.links)] {
            for (k, v) in theirs {
                let f = mine.entry(k).or_default();
                f.seen += v.seen;
                f.total = f.total.max(v.total);
                f.alloc = f.alloc.max(v.alloc);
                f.private += v.private;
            }
        }
    }

    /// Bytes the disk gets back.
    pub fn bytes(&self) -> u64 {
        let families = self.clones.values().chain(self.links.values());
        self.plain + families.map(|f| if f.seen >= f.total { f.alloc.max(f.private) } else { f.private }).sum::<u64>()
    }

    /// Allocated size, as Finder and `du` show it.
    pub fn shown(&self) -> u64 {
        self.shown
    }
}

/// What APFS says about a file's data stream (see `bulk::Ent`).
#[derive(Default)]
struct Stream {
    id: u64,
    flags: u64,
    copies: u32,
}

/// `getattrlist` with extended common attributes: u32 length, then `want` bytes in bit order.
fn attrs(path: &Path, attrs: u32, want: usize) -> Option<[u8; 32]> {
    const OPT_NOFOLLOW: u32 = 0x0000_0001;
    const OPT_CMN_EXTENDED: u32 = 0x0000_0020;
    let c = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str())).ok()?;
    let mut req: libc::attrlist = unsafe { std::mem::zeroed() };
    req.bitmapcount = 5; // ATTR_BIT_MAP_COUNT
    req.forkattr = attrs;
    let mut buf = [0u8; 32];
    let rc = unsafe { libc::getattrlist(c.as_ptr(), (&mut req as *mut libc::attrlist).cast(), buf.as_mut_ptr().cast(), buf.len(), OPT_NOFOLLOW | OPT_CMN_EXTENDED) };
    (rc == 0 && u32::from_ne_bytes(buf[..4].try_into().unwrap()) as usize == 4 + want).then_some(buf)
}

fn u64_at(b: &[u8; 32], at: usize) -> u64 {
    u64::from_ne_bytes(b[at..at + 8].try_into().unwrap())
}

fn ext_attrs(path: &Path) -> Option<Stream> {
    // ATTR_CMNEXT_CLONEID | ATTR_CMNEXT_EXT_FLAGS | ATTR_CMNEXT_CLONE_REFCNT
    let b = attrs(path, 0x100 | 0x200 | 0x1000, 20)?;
    Some(Stream { id: u64_at(&b, 4), flags: u64_at(&b, 12), copies: u32::from_ne_bytes(b[20..24].try_into().unwrap()) })
}

fn private_bytes(path: &Path) -> Option<u64> {
    attrs(path, 0x8, 8).map(|b| u64_at(&b, 4)) // ATTR_CMNEXT_PRIVATESIZE
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const MB: u64 = 1024 * 1024;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(n: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("disko-reclaim-{n}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(d.join("a")).unwrap();
            fs::create_dir_all(d.join("b")).unwrap();
            Tmp(d)
        }
        fn write(&self, rel: &str, mb: u64) -> PathBuf {
            let p = self.0.join(rel);
            fs::write(&p, (0..mb * MB).map(|i| (i % 251) as u8 + 1).collect::<Vec<u8>>()).unwrap();
            p
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn near(a: u64, b: u64) -> bool {
        a.abs_diff(b) < MB / 4
    }

    #[test]
    fn plain_files_count_in_full() {
        let t = Tmp::new("plain");
        t.write("a/x", 3);
        let r = Reclaim::of([t.0.join("a")]);
        assert!(near(r.bytes(), 3 * MB) && near(r.shown(), 3 * MB), "{r:?}");
    }

    #[test]
    fn a_clone_gives_nothing_back_until_every_copy_goes() {
        let t = Tmp::new("clone");
        let x = t.write("a/x", 4);
        assert!(Command::new("/bin/cp").arg("-c").arg(&x).arg(t.0.join("b/x")).status().unwrap().success());
        let one = Reclaim::of([t.0.join("b")]);
        assert!(near(one.shown(), 4 * MB) && near(one.bytes(), 0), "{one:?}");
        let both = Reclaim::of([t.0.join("a"), t.0.join("b")]);
        assert!(near(both.shown(), 8 * MB) && near(both.bytes(), 4 * MB), "{both:?}");
        // Measured one after the other, with the first already deleted in between.
        let mut r = Reclaim::of([t.0.join("a")]);
        fs::remove_dir_all(t.0.join("a")).unwrap();
        r.merge(Reclaim::of([t.0.join("b")]));
        assert!(near(r.bytes(), 4 * MB), "{r:?}");
    }

    #[test]
    fn a_hard_link_gives_nothing_back_until_every_link_goes() {
        let t = Tmp::new("link");
        let x = t.write("a/x", 2);
        fs::hard_link(&x, t.0.join("b/x")).unwrap();
        assert!(near(Reclaim::of([t.0.join("b")]).bytes(), 0));
        assert!(near(Reclaim::of([t.0.join("a"), t.0.join("b")]).bytes(), 2 * MB));
    }
}
