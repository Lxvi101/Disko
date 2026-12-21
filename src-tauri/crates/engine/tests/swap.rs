//! A scan that finishes while folders are being refreshed must not swap the tree under them.

use disko_core::{Category, WalkMatcher};
use disko_engine::{Engine, EngineConfig};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct None_;
impl WalkMatcher for None_ {
    fn on_dir(&self, _: &Path, _: &str, _: &[&str]) -> Option<u32> {
        None
    }
    fn on_file(&self, _: &Path, _: &str, _: u64, _: i64) -> Option<u32> {
        None
    }
    fn category(&self, _: u32) -> Category {
        Category::Build
    }
}

#[test]
fn refreshing_while_a_scan_ends_is_safe() {
    let base = std::env::temp_dir().join(format!("disko-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("root")).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let root = base.join("root");
    for i in 0..60 {
        for j in 0..10 {
            std::fs::create_dir_all(root.join(format!("d{i}/s{j}"))).unwrap();
        }
    }
    let e = Engine::with_config(base.join("snap.bin"), EngineConfig { root: root.clone(), threads: 4, assume_fda: Some(true), ..Default::default() });
    let scan = |e: &Engine| e.scan(Arc::new(None_), Arc::new(AtomicBool::new(false)), &|_| {}).unwrap();
    scan(&e);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        // New folders every time, so each refresh walks and adds nodes at the end of the tree.
        let t = s.spawn(|| {
            let mut n = 0;
            while !stop.load(Ordering::Relaxed) {
                n += 1;
                let d = root.join(format!("d{}", n % 60));
                for k in 0..20 {
                    std::fs::create_dir_all(d.join(format!("new{n}/{k}/x"))).unwrap();
                }
                e.refresh(&[d.to_string_lossy().into()], &None_, &|_| {});
                std::fs::remove_dir_all(d.join(format!("new{n}"))).unwrap();
                e.refresh(&[d.to_string_lossy().into()], &None_, &|_| {});
            }
        });
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end && !t.is_finished() {
            scan(&e);
        }
        stop.store(true, Ordering::Relaxed);
        t.join().expect("a refresh crashed while a scan replaced the tree");
    });
    let _ = std::fs::remove_dir_all(&base);
}
