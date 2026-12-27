//! The running Disko, without any UI: one engine, one clutter set, memory, and the current
//! findings. The Tauri app and the MCP server (`Disko --mcp`) both drive a `Hub`; the app passes
//! an `emit` that forwards events to the webview.

use disko_clutter::{Clutter, PatternRule};
use disko_core::{ops, Action, Category, CleanFailure, CleanResult, Finding, Matched, Safety, ScanProgress, Trashed, TreeNode, VolumeInfo, WalkMatcher};
use disko_engine::{Engine, EngineEvent, WatchHandle};
use crate::history::{self, History};
use disko_clutter::worktrees::{self, Worktree};
use disko_memory::{LearnedMatcher, Memory, MemoryOp, Store};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Tags at or above this come from learned/community rules; below, from the clutter crate.
const LEARNED_BASE: u32 = 1 << 30;

/// Shown on a root-owned item that only goes to the Trash: Disko can't move it there itself.
const ADMIN_ONLY: &str = "Only an administrator can remove this, in Finder";

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Clutter's matcher plus learned rules, swappable when memory changes.
struct Matchers {
    clutter: RwLock<Arc<Clutter>>,
    clutter_m: RwLock<Arc<dyn WalkMatcher>>,
    learned: RwLock<Arc<LearnedMatcher>>,
}

impl WalkMatcher for Matchers {
    fn on_dir(&self, path: &Path, name: &str, siblings: &[&str]) -> Option<u32> {
        if let Some(t) = self.clutter_m.read().unwrap_or_else(std::sync::PoisonError::into_inner).on_dir(path, name, siblings) {
            return Some(t);
        }
        self.learned.read().unwrap_or_else(std::sync::PoisonError::into_inner).on_dir(path, name, siblings)
    }
    fn on_file(&self, path: &Path, name: &str, bytes: u64, mtime: i64) -> Option<u32> {
        if let Some(t) = self.clutter_m.read().unwrap_or_else(std::sync::PoisonError::into_inner).on_file(path, name, bytes, mtime) {
            return Some(t);
        }
        self.learned.read().unwrap_or_else(std::sync::PoisonError::into_inner).on_file(path, name, bytes, mtime)
    }
    fn category(&self, tag: u32) -> Category {
        if tag >= LEARNED_BASE {
            self.learned.read().unwrap_or_else(std::sync::PoisonError::into_inner).category(tag)
        } else {
            self.clutter_m.read().unwrap_or_else(std::sync::PoisonError::into_inner).category(tag)
        }
    }
}

#[derive(Default)]
struct Pending {
    upsert: BTreeMap<String, Finding>,
    remove: BTreeSet<String>,
    changed: BTreeSet<String>,
}

/// A measured finding: its allocated size when measured, and how much of that is shared with copies
/// elsewhere, so removing it wouldn't give it back.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Measured {
    shown: u64,
    shared: u64,
    /// Unix seconds.
    at: i64,
}

impl Measured {
    /// Whether to measure a finding that now shows `shown` again.
    fn stale(&self, shown: u64, now: i64) -> bool {
        let age = now - self.at;
        // A folder that keeps changing (a build running) at most every 10 minutes; any other once a
        // day, as copies elsewhere come and go.
        !(0..86_400).contains(&age) || self.shown != shown && age > 600
    }
}

/// Measurements outlive the process: every `disko` command and agent session would do them again.
fn measured_file() -> std::path::PathBuf {
    disko_core::paths::cache_dir().join("measured.json")
}

fn load_measured() -> HashMap<String, Measured> {
    std::fs::read(measured_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Smaller findings aren't worth measuring.
const MEASURE_MIN: u64 = 10_000_000;

pub struct Hub {
    pub engine: Arc<Engine>,
    matchers: Arc<Matchers>,
    store: Mutex<Store>,
    findings: RwLock<BTreeMap<String, Finding>>,
    /// Findings not shown because another one already covers their space
    /// (`disko_clutter::overlap`), so no bytes are counted twice.
    shadowed: Mutex<HashSet<String>>,
    /// Findings a clean couldn't remove, and why (shown as `busy`, so they aren't counted or
    /// offered again). `true`: in use, rechecked every few seconds; `false`: refused (permissions,
    /// a failed command), until the next scan.
    blocked: Mutex<HashMap<String, (String, bool)>>,
    /// Items of app storage pages (`app_storage`), so `clean` can remove them by id. Not clutter:
    /// never listed, never in routines.
    storage: RwLock<BTreeMap<String, Finding>>,
    /// What findings really give back (`disko_core::reclaim`), by finding id.
    measured: Mutex<HashMap<String, Measured>>,
    /// Findings to measure (again).
    unmeasured: Mutex<BTreeSet<String>>,
    cleanup: Mutex<()>,
    emit: Emit,
    pending: Mutex<Pending>,
    scanning: AtomicBool,
    cancel: Mutex<Arc<AtomicBool>>,
    progress: Mutex<ScanProgress>,
    watch: Mutex<Option<WatchHandle>>,
    started: AtomicBool,
    last_done: Mutex<Option<Instant>>,
    snapshot_age: Mutex<Option<Duration>>,
    /// Folder sizes and free space over time.
    history: Mutex<History>,
    /// Every Git worktree, as last looked at.
    worktrees: Mutex<Option<(Instant, Vec<Worktree>)>>,
    /// The MCP process watches and answers but leaves the full scan to the app when one runs.
    pub headless: bool,
}

fn learned_rules(store: &mut Store) -> Vec<disko_memory::LearnedRule> {
    store.active_rules()
}

impl Hub {
    pub fn new(emit: Emit, headless: bool) -> Arc<Hub> {
        let engine = Engine::new(disko_core::paths::cache_dir().join("snapshot.bin"));
        let mut store = Store::open_default();
        let home = disko_core::paths::home();
        let rules = learned_rules(&mut store);
        let clutter = Clutter::new(Vec::<PatternRule>::new());
        let matchers = Arc::new(Matchers {
            clutter_m: RwLock::new(clutter.matcher()),
            clutter: RwLock::new(clutter),
            learned: RwLock::new(Arc::new(LearnedMatcher::new(&rules, &home, LEARNED_BASE))),
        });
        let hub = Arc::new(Hub {
            engine,
            matchers,
            store: Mutex::new(store),
            findings: RwLock::new(BTreeMap::new()),
            shadowed: Mutex::new(HashSet::new()),
            blocked: Mutex::new(HashMap::new()),
            storage: RwLock::new(BTreeMap::new()),
            measured: Mutex::new(load_measured()),
            unmeasured: Mutex::new(BTreeSet::new()),
            cleanup: Mutex::new(()),
            emit,
            pending: Mutex::new(Pending::default()),
            scanning: AtomicBool::new(false),
            cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
            progress: Mutex::new(ScanProgress { phase: "none".into(), ..Default::default() }),
            watch: Mutex::new(None),
            started: AtomicBool::new(false),
            last_done: Mutex::new(None),
            snapshot_age: Mutex::new(None),
            history: Mutex::new(History::load(&history::file())),
            worktrees: Mutex::new(None),
            headless,
        });
        hub.spawn_flusher();
        hub.spawn_measurer();
        hub
    }

    fn clutter(&self) -> Arc<Clutter> {
        self.matchers.clutter.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    // ---------- events ----------

    fn spawn_flusher(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("disko-flush".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(200));
                let Some(hub) = weak.upgrade() else { return };
                hub.flush();
            })
            .ok();
    }

    /// Work out what findings really give back, one at a time in the background: the scan is fast
    /// because it doesn't look at how files share their blocks.
    fn spawn_measurer(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("disko-measure".into())
            .spawn(move || {
                // Never in the way of anything else.
                #[cfg(target_os = "macos")]
                unsafe {
                    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
                }
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let Some(hub) = weak.upgrade() else { return };
                    hub.measure_pending(1);
                }
            })
            .ok();
    }

    /// `threads`: more than one only when someone waits for the answer.
    pub fn measure_pending(&self, threads: usize) {
        let ids: Vec<String> = std::mem::take(&mut *self.unmeasured.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).into_iter().collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 1..threads.min(ids.len()) {
                s.spawn(|| self.measure_from(&ids, &next));
            }
            self.measure_from(&ids, &next);
        });
        if !ids.is_empty() {
            self.save_measured();
        }
    }

    fn save_measured(&self) {
        let now = disko_memory::now();
        let json = {
            let mut m = self.measured.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            m.retain(|_, x| now - x.at < 7 * 86_400);
            serde_json::to_vec(&*m)
        };
        // Written aside and renamed: the app and agents' processes share it.
        let (to, tmp) = (measured_file(), measured_file().with_extension(format!("{}.tmp", std::process::id())));
        if json.is_ok_and(|j| std::fs::write(&tmp, j).is_ok()) {
            let _ = std::fs::rename(&tmp, to);
        }
    }

    fn measure_from(&self, ids: &[String], next: &std::sync::atomic::AtomicUsize) {
        while let Some(id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) {
            let Some(f) = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned() else { continue };
            let r = disko_core::reclaim::Reclaim::of(&f.paths);
            let shown = f.bytes + f.shared;
            // Only what was seen to be shared, and never below what goes for sure: folders can be
            // unreadable, and some rules count less than their folders hold.
            let shared = shown.saturating_sub(r.bytes()).min(r.shown().saturating_sub(r.bytes()));
            self.measured.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.clone(), Measured { shown, shared, at: disko_memory::now() });
            // It may have changed meanwhile; `upsert` applies the measurement to the current one.
            let now = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned();
            if let Some(now) = now.filter(|n| n.shared != shared) {
                self.upsert(vec![now]);
            }
        }
    }

    /// `bytes` becomes what removing the finding gives back, `shared` the rest.
    fn apply_measured(&self, f: &mut Finding) {
        if f.paths.is_empty() || matches!(f.action, Action::Inspect | Action::Evict | Action::ClearDownloads) {
            return;
        }
        let shown = f.bytes + f.shared;
        let known = self.measured.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&f.id).copied();
        if shown >= MEASURE_MIN && known.is_none_or(|m| m.stale(shown, disko_memory::now())) {
            self.unmeasured.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(f.id.clone());
        }
        // Until it's measured again, what was shared before most likely still is.
        f.shared = known.map(|m| m.shared.min(shown)).unwrap_or(0);
        f.bytes = shown - f.shared;
    }

    fn flush(&self) {
        let p = std::mem::take(&mut *self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if !p.upsert.is_empty() {
            let list: Vec<&Finding> = p.upsert.values().collect();
            (self.emit)("clutter:upsert", json!(list));
        }
        if !p.remove.is_empty() {
            (self.emit)("clutter:remove", json!(p.remove));
        }
        if !p.changed.is_empty() {
            (self.emit)("tree:changed", json!({ "paths": p.changed }));
        }
    }

    fn upsert(&self, list: Vec<Finding>) {
        if list.is_empty() {
            return;
        }
        let home = disko_core::paths::home().to_string_lossy().to_string();
        let (announce, hide) = {
            let mut map = self.findings.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let blocked = self.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut touched = Vec::with_capacity(list.len());
            for mut f in list {
                touched.push(f.id.clone());
                self.apply_measured(&mut f);
                // Nobody can remove what System Integrity Protection guards: not clutter.
                let sip = f.paths.iter().any(|p| !p.starts_with(&home) && disko_clutter::util::sip_protected(Path::new(p)));
                // Findings that act through a tool or only explain something may have no paths or size.
                let keep_without_size = matches!(f.action, disko_core::Action::Inspect | disko_core::Action::Command { .. } | disko_core::Action::ClearDownloads);
                if sip || !keep_without_size && (f.paths.is_empty() || f.bytes + f.shared == 0 && f.category != Category::Leftovers && f.category != Category::OldVersions) {
                    map.remove(&f.id);
                    continue;
                }
                if f.busy.is_none() {
                    if let Some((why, _)) = blocked.get(&f.id) {
                        f.busy = Some(why.clone());
                    } else if f.admin && !(f.safety == Safety::Safe && f.action == Action::Delete) {
                        f.busy = Some(ADMIN_ONLY.into());
                    }
                }
                map.insert(f.id.clone(), f);
            }
            let mut shadowed = self.shadowed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (mut hide, show) = disko_clutter::overlap::reshadow(&map, &mut shadowed, &touched);
            let mut announce = Vec::new();
            for id in touched.iter().chain(show.iter()) {
                match map.get(id) {
                    Some(f) if !shadowed.contains(id) => announce.push(f.clone()),
                    _ => hide.push(id.clone()),
                }
            }
            (announce, hide)
        };
        self.publish(announce, hide);
    }

    /// Queue findings for the UI (the kept ones as removals) and ids to take away.
    fn publish(&self, announce: Vec<Finding>, mut hide: Vec<String>) {
        let mut visible = Vec::new();
        {
            let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let keep = store.keep();
            for f in announce {
                if keep.finding_kept_by(&f).is_some() { hide.push(f.id) } else { visible.push(f) }
            }
        }
        let mut p = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for f in visible {
            p.remove.remove(&f.id);
            p.upsert.insert(f.id.clone(), f);
        }
        for id in hide {
            p.upsert.remove(&id);
            p.remove.insert(id);
        }
    }

    fn drop_findings(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let show = {
            let mut map = self.findings.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in ids {
                map.remove(id);
            }
            let mut shadowed = self.shadowed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (_, show) = disko_clutter::overlap::reshadow(&map, &mut shadowed, ids);
            show.iter().filter_map(|id| map.get(id).cloned()).collect::<Vec<_>>()
        };
        self.publish(show, ids.to_vec());
    }

    fn changed(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).changed.extend(paths);
    }

    fn on_event(&self, ev: EngineEvent) {
        match ev {
            EngineEvent::Progress(p) => {
                *self.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.clone();
                (self.emit)("scan:progress", json!(p));
            }
            EngineEvent::Tree(t) => (self.emit)("scan:tree", json!(t)),
            EngineEvent::Matched(m) => self.on_matched(m),
            EngineEvent::Changed(paths) => self.changed(paths),
            EngineEvent::Gone(paths) => self.on_gone(paths),
            EngineEvent::Volume(v) => (self.emit)("volume", json!(v)),
            EngineEvent::NeedsScan(_) => {
                if !self.headless || !self.engine_has_tree() {
                    self.clone_and_scan();
                }
            }
        }
    }

    fn on_matched(&self, m: Matched) {
        let f = if m.tag >= LEARNED_BASE {
            self.matchers.learned.read().unwrap_or_else(std::sync::PoisonError::into_inner).finding(&m)
        } else {
            self.clutter().on_matched(m)
        };
        if let Some(f) = f {
            self.upsert(vec![f]);
        }
    }

    /// Paths deleted outside Disko: findings lose those paths; empty ones disappear.
    fn on_gone(&self, gone: Vec<String>) {
        let gone: HashSet<String> = gone.into_iter().collect();
        let mut drop = Vec::new();
        let mut update = Vec::new();
        {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            for f in map.values() {
                if !f.paths.iter().any(|p| gone.contains(p) || gone.iter().any(|g| p.starts_with(&format!("{}/", g)))) {
                    continue;
                }
                let left: Vec<String> = f.paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).cloned().collect();
                if left.is_empty() {
                    drop.push(f.id.clone());
                } else {
                    let mut g = f.clone();
                    g.shared = 0;
                    g.bytes = left.iter().map(|p| self.engine.size_of(p).map(|n| n.bytes).unwrap_or(0)).sum();
                    g.paths = left;
                    update.push(g);
                }
            }
        }
        self.drop_findings(&drop);
        self.upsert(update);
    }

    fn engine_has_tree(&self) -> bool {
        self.engine.tree(None, 0).is_some()
    }

    // ---------- lifecycle ----------

    /// First call: show the snapshot instantly, start watching, run probes, and scan if needed.
    /// Later calls do nothing.
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        // Disko 0.x kept a ~200 MB scan database per scan in ~/.disko/reports; 1.0 needs none of it.
        std::thread::spawn(|| {
            let old = disko_core::paths::home().join(".disko");
            let reports = old.join("reports");
            if reports.is_dir() {
                let _ = ops::delete(&reports);
            }
            let _ = std::fs::remove_dir(&old); // only if now empty
        });
        let age = self.engine.load_snapshot();
        *self.snapshot_age.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = age;
        if let Some(t) = self.engine.tree(None, 3) {
            (self.emit)("scan:tree", json!(t));
        }
        // Learned rules without ** are cheap to check directly.
        let hub = self.clone();
        std::thread::spawn(move || {
            let (rules, home) = {
                let mut s = hub.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (s.active_rules(), s.home().to_path_buf())
            };
            hub.upsert(disko_memory::rules::static_findings(&rules, &home, 200));
        });
        self.start_watch();
        // Without any history, one full scan tells what's new from the files' creation dates.
        let no_history = !self.headless && self.history().notes.is_empty();
        if self.engine.needs_scan() || no_history {
            self.clone_and_scan();
        } else {
            // Up to date from the snapshot + FSEvents replay: findings still need the probes and
            // the matched folders the snapshot already knows.
            let hub = self.clone();
            std::thread::spawn(move || hub.run_probes());
            let hub = self.clone();
            std::thread::spawn(move || {
                hub.rematch_from_snapshot();
                hub.tree_probes();
            });
        }
        let hub = self.clone();
        std::thread::spawn(move || hub.background_loop());
    }

    /// For the `disko` command line: load the snapshot (or scan, if there's none or it's unusable)
    /// and find clutter, all before returning. No watching, no background work.
    pub fn start_blocking(self: &Arc<Self>, on_progress: &(dyn Fn(&ScanProgress) + Sync)) {
        self.started.store(true, Ordering::SeqCst);
        let age = self.engine.load_snapshot();
        *self.snapshot_age.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = age;
        {
            let (rules, home) = {
                let mut s = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (s.active_rules(), s.home().to_path_buf())
            };
            self.upsert(disko_memory::rules::static_findings(&rules, &home, 200));
        }
        if self.engine.needs_scan() {
            let hub = self.clone();
            let probes = std::thread::spawn(move || hub.run_probes());
            let sink = |ev: EngineEvent| {
                if let EngineEvent::Progress(p) = &ev {
                    on_progress(p);
                }
                self.on_event(ev);
            };
            let m: Arc<dyn WalkMatcher> = self.matchers.clone();
            if self.engine.scan(m, Arc::new(AtomicBool::new(false)), &sink).is_ok() {
                *self.snapshot_age.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Duration::ZERO);
                let _ = self.engine.save_snapshot();
            }
            let _ = probes.join();
        } else {
            let hub = self.clone();
            let probes = std::thread::spawn(move || hub.run_probes());
            self.rematch_from_snapshot();
            let _ = probes.join();
        }
        self.tree_probes();
        self.flush();
    }

    fn start_watch(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let sink: Arc<dyn Fn(EngineEvent) + Send + Sync> = Arc::new(move |ev| {
            if let Some(h) = weak.upgrade() {
                h.on_event(ev);
            }
        });
        let m: Arc<dyn WalkMatcher> = self.matchers.clone();
        *self.watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(self.engine.watch(m, sink));
    }

    /// After loading a snapshot without rescanning, ask the engine for the matched folders' totals.
    fn rematch_from_snapshot(&self) {
        for m in self.engine.matched_under(None) {
            self.on_matched(m);
        }
    }

    fn run_probes(&self) {
        let clutter = self.clutter();
        clutter.probes(&|list| self.upsert(list));
    }

    /// What only shows once the whole disk is known: Xcode builds outside DerivedData, and Git's
    /// worktrees wherever they are.
    fn tree_probes(&self) {
        let caches: Vec<std::path::PathBuf> = self.engine.dirs_named("ModuleCache.noindex").into_iter().map(Into::into).collect();
        let builds = disko_clutter::probes::xcode::builds_elsewhere(&self.clutter(), &caches);
        self.upsert(builds);
        self.look_at_worktrees();
    }

    fn look_at_worktrees(&self) -> Vec<Worktree> {
        let lists: Vec<std::path::PathBuf> = self
            .engine
            .dirs_named("worktrees")
            .into_iter()
            .map(std::path::PathBuf::from)
            .filter(|p| p.parent().is_some_and(|g| g.join("HEAD").is_file() && g.join("objects").is_dir()))
            .collect();
        let size = |p: &Path| self.engine.size_of(&p.to_string_lossy()).map(|n| disko_clutter::util::Size { bytes: n.bytes, files: n.files, newest: n.newest });
        let list = worktrees::find(&self.clutter(), &lists, &size);
        let found = worktrees::findings(&list);
        let gone: Vec<String> = {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.values().filter(|f| f.rule == worktrees::RULE && !found.iter().any(|x| x.id == f.id)).map(|f| f.id.clone()).collect()
        };
        self.drop_findings(&gone);
        self.upsert(found);
        *self.worktrees.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), list.clone()));
        list
    }

    /// Every Git worktree with its state; looked at again when the last look is a minute old.
    /// Ones on the keep list say so and can't be picked.
    pub fn worktrees(&self) -> Vec<Worktree> {
        let last = self.worktrees.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut list = match last {
            Some((at, l)) if at.elapsed() < Duration::from_secs(60) => l,
            _ => self.look_at_worktrees(),
        };
        list.retain(|w| Path::new(&w.path).exists());
        let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let keep = store.keep();
        for w in list.iter_mut().filter(|w| keep.kept_by(&w.path).is_some()) {
            w.state = worktrees::State::Kept;
            w.note = "On your keep list".into();
            w.finding = None;
        }
        list
    }

    fn history(&self) -> std::sync::MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn folders_now(&self) -> BTreeMap<String, u64> {
        self.engine.folders_over(history::MIN_FOLDER, history::DEPTH).into_iter().collect()
    }

    /// Write down free space and folder sizes when it's time to. Only the app does, never the MCP
    /// process or the command line.
    fn take_notes(&self, scanned: bool) {
        if self.headless || self.snapshot_age().is_none() || self.is_scanning() {
            return;
        }
        let now = disko_memory::now();
        let mut h = self.history();
        let mut changed = h.note_free(now, disko_engine::free_space());
        if scanned || h.wants_note(now) {
            let folders = self.folders_now();
            if scanned {
                h.estimate(now, &folders, &|since| self.engine.added_since(since, history::MIN_FOLDER));
                changed = true;
            }
            if h.wants_note(now) {
                h.note(now, folders);
                changed = true;
            }
        }
        if changed {
            h.save(&history::file());
        }
    }

    /// What arrived per hour in the last 30 days and is still there, by kind.
    pub fn timeline(&self) -> crate::timeline::Timeline {
        crate::timeline::timeline(&self.engine, &disko_core::paths::home().to_string_lossy(), disko_memory::now())
    }

    /// The things that arrived between two moments, largest first.
    pub fn added(&self, from: i64, to: i64) -> Vec<crate::timeline::Row> {
        let findings = self.all_findings();
        let keep = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep().clone();
        let procs = self.clutter().procs();
        // Small things only when there's little: enough rows to explain the span, not thousands.
        let total: u64 = self.engine.added_since(from, 0).iter().filter(|(p, _)| p == "/").map(|x| x.1).sum();
        let min = (total / 400).clamp(5_000_000, 100_000_000);
        let mut rows = crate::timeline::added(&self.engine, &disko_core::paths::home().to_string_lossy(), from, to, min, &findings, &|p| {
            if keep.kept_by(p).is_some() {
                return Some("On your keep list".into());
            }
            if keep.is_kept(p) {
                return Some("Something in it is on your keep list".into());
            }
            in_use(&procs, p)
        });
        rows.truncate(300);
        rows
    }

    /// Free space over time and what grew in the last days.
    pub fn changes(&self) -> history::Changes {
        if self.headless {
            *self.history() = History::load(&history::file());
        } else {
            self.take_notes(false);
        }
        let folders = self.folders_now();
        let findings: Vec<Finding> = self.visible_findings().into_iter().filter(|f| f.busy.is_none() && !matches!(f.action, Action::Inspect)).collect();
        let removable = |p: &str| {
            let inside = |x: &str| x == p || x.strip_prefix(p).is_some_and(|r| r.starts_with('/'));
            let hits: Vec<&Finding> = findings.iter().filter(|f| !f.paths.is_empty() && f.paths.iter().all(|x| inside(x))).collect();
            (hits.iter().map(|f| f.bytes).sum(), hits.iter().map(|f| f.id.clone()).collect())
        };
        let home = disko_core::paths::home().to_string_lossy().to_string();
        let h = self.history().clone();
        h.changes(disko_memory::now(), &home, &folders, &removable)
    }

    fn clone_and_scan(&self) {
        // `on_event` only has &self; scanning needs an Arc. Every Hub lives in an Arc, so find it
        // through the watch sink's owner: simplest is a global registry.
        if let Some(h) = HUB.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(|w| w.upgrade()) {
            h.rescan();
        }
    }

    /// Start (or restart) the one scan in the background.
    pub fn rescan(self: &Arc<Self>) {
        let cancel = {
            let mut c = self.cancel.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            c.store(true, Ordering::SeqCst);
            let fresh = Arc::new(AtomicBool::new(false));
            *c = fresh.clone();
            fresh
        };
        let hub = self.clone();
        std::thread::Builder::new()
            .name("disko-scan".into())
            .spawn(move || {
                // Wait for a previous scan to notice its cancel flag.
                while hub.scanning.swap(true, Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                }
                hub.clutter().reset();
                // A fresh look at everything a clean couldn't remove last time.
                hub.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
                (hub.emit)("scan:progress", json!(ScanProgress { phase: "probes".into(), ..Default::default() }));
                let probes = {
                    let h = hub.clone();
                    std::thread::spawn(move || h.run_probes())
                };
                let weak = Arc::downgrade(&hub);
                let sink = move |ev: EngineEvent| {
                    if let Some(h) = weak.upgrade() {
                        h.on_event(ev);
                    }
                };
                let m: Arc<dyn WalkMatcher> = hub.matchers.clone();
                let res = hub.engine.scan(m, cancel.clone(), &sink);
                let _ = probes.join();
                hub.scanning.store(false, Ordering::SeqCst);
                if res.is_ok() && !cancel.load(Ordering::SeqCst) {
                    *hub.last_done.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
                    *hub.snapshot_age.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Duration::ZERO);
                    let mut p = hub.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    p.phase = "done".into();
                    p.fraction = 1.0;
                    *hub.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = p.clone();
                    (hub.emit)("scan:progress", json!(p));
                    (hub.emit)("volume", json!(hub.engine.volume()));
                    hub.take_notes(true);
                    hub.tree_probes();
                    (hub.emit)("changes", Value::Null);
                }
                if let Err(e) = res {
                    eprintln!("disko: scan failed: {e}");
                }
            })
            .ok();
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    pub fn progress(&self) -> ScanProgress {
        self.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn snapshot_age(&self) -> Option<Duration> {
        if let Some(t) = *self.last_done.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            return Some(t.elapsed());
        }
        *self.snapshot_age.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every few seconds: pick up memory changes made by agents; every 10 minutes: due routines.
    fn background_loop(self: Arc<Self>) {
        let mut last_routines = Instant::now() - Duration::from_secs(3600);
        let mut tick = 0u64;
        loop {
            std::thread::sleep(Duration::from_secs(3));
            tick += 1;
            if tick.is_multiple_of(5) {
                self.recheck_blocked();
            }
            if tick.is_multiple_of(200) {
                self.take_notes(false);
            }
            let changed = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).refresh();
            if changed {
                self.memory_changed();
            }
            if !self.headless && !self.is_scanning() && last_routines.elapsed() > Duration::from_secs(600) {
                last_routines = Instant::now();
                self.run_due_routines();
            }
        }
    }

    /// Findings a clean skipped because something was using them come back once it stopped.
    fn recheck_blocked(&self) {
        let ids: Vec<String> = self.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(_, (_, recheck))| *recheck).map(|(id, _)| id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        let clutter = self.clutter();
        let procs = clutter.fresh_procs();
        let (free, gone): (Vec<Finding>, Vec<String>) = {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            let gone = ids.iter().filter(|id| !map.contains_key(*id)).cloned().collect();
            let free = ids.iter().filter_map(|id| map.get(id)).filter(|f| clutter.busy_now(f, &procs).is_none()).cloned().collect();
            (free, gone)
        };
        {
            let mut blocked = self.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in gone.iter().chain(free.iter().map(|f| &f.id)) {
                blocked.remove(id);
            }
        }
        self.upsert(free.into_iter().map(|mut f| {
            f.busy = None;
            f
        }).collect());
    }

    /// Findings a clean left in place: mark them with why, so they're neither counted as
    /// clutter you can remove nor offered again until that changes.
    fn mark_blocked(&self, findings: &[Finding], result: &CleanResult) {
        let mut why: HashMap<&str, (&str, bool)> = HashMap::new();
        for x in &result.skipped {
            let recheck = x.error != disko_clutter::clean::NEEDS_ADMIN;
            why.entry(x.path.as_str()).or_insert((x.error.as_str(), recheck));
        }
        for x in &result.failed {
            why.entry(x.path.as_str()).or_insert((x.error.as_str(), false));
        }
        let mut marked = Vec::new();
        {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut blocked = self.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for f in findings.iter().filter(|f| !result.removed.contains(&f.id)) {
                let Some(current) = map.get(&f.id) else { continue };
                let Some((reason, recheck)) = f.paths.iter().map(String::as_str).chain(std::iter::once(f.title.as_str())).find_map(|p| why.get(p)) else { continue };
                if reason.contains("keep list") {
                    continue;
                }
                let reason = if *reason == disko_clutter::clean::NEEDS_ADMIN { ADMIN_ONLY } else { reason };
                blocked.insert(f.id.clone(), (reason.to_string(), *recheck));
                let mut g = current.clone();
                g.busy = Some(reason.to_string());
                marked.push(g);
            }
        }
        self.upsert(marked);
    }

    // ---------- queries ----------

    pub fn visible_findings(&self) -> Vec<Finding> {
        let all = self.all_findings();
        let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let keep = store.keep();
        let mut v: Vec<Finding> = all.into_iter().filter(|f| keep.finding_kept_by(f).is_none()).collect();
        v.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        v
    }

    /// Every finding, kept ones included, without those another finding already covers.
    pub fn all_findings(&self) -> Vec<Finding> {
        let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let shadowed = self.shadowed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        map.values().filter(|f| !shadowed.contains(&f.id)).cloned().collect()
    }

    pub fn volume(&self) -> VolumeInfo {
        self.engine.volume()
    }

    /// One app's storage page. Its items become cleanable by id; kept ones are marked busy.
    pub fn app_storage(&self, path: &str) -> Option<disko_apps::AppStorage> {
        let mut st = disko_apps::storage(Path::new(path))?;
        {
            let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let keep = store.keep();
            for f in st.groups.iter_mut().flat_map(|g| g.items.iter_mut()) {
                if keep.finding_kept_by(f).is_some() {
                    f.busy = Some("On your keep list".into());
                }
            }
        }
        let mut map = self.storage.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        for f in st.groups.iter().flat_map(|g| g.items.iter()) {
            map.insert(f.id.clone(), f.clone());
        }
        Some(st)
    }

    // ---------- cleaning ----------

    /// Clean findings by id (each with its own action, or the Trash when `trash_ids`), and plain
    /// paths (always to the Trash). The tree and findings update before this returns.
    pub fn clean(&self, ids: &[String], trash_ids: &[String], paths: &[String]) -> CleanResult {
        let _cleanup = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _live = self.live_volume();
        let storage_ids: HashSet<String>;
        let mut findings: Vec<Finding> = {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            let smap = self.storage.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut v: Vec<Finding> = Vec::new();
            for id in ids.iter().chain(trash_ids.iter()) {
                if v.iter().any(|f| &f.id == id) {
                    continue;
                }
                if let Some(f) = map.get(id).or_else(|| smap.get(id)) {
                    v.push(f.clone());
                }
            }
            storage_ids = v.iter().filter(|f| smap.contains_key(&f.id)).map(|f| f.id.clone()).collect();
            // A tool command (e.g. `brew cleanup`) removes everything it owns, so every finding
            // sharing it joins the request: its keep/busy checks apply and it's reported honestly.
            let cmds: Vec<Vec<String>> = v
                .iter()
                .filter_map(|f| match &f.action {
                    disko_core::Action::Command { argv, .. } if !trash_ids.contains(&f.id) => Some(argv.clone()),
                    _ => None,
                })
                .collect();
            if !cmds.is_empty() {
                for f in map.values().chain(smap.values()) {
                    if v.iter().any(|x| x.id == f.id) {
                        continue;
                    }
                    if let disko_core::Action::Command { argv, .. } = &f.action {
                        if cmds.contains(argv) {
                            v.push(f.clone());
                        }
                    }
                }
            }
            v
        };
        // Storage items: what only the app's profile knows (a simulator booted meanwhile, an
        // Adobe app opened, a CLI version now in use) keeps them, like busy findings.
        let mut storage_skipped: Vec<CleanFailure> = Vec::new();
        let free_before = disko_engine::free_space();
        let selected_paths: Vec<String> = findings.iter().flat_map(|f| f.paths.iter()).chain(paths).cloned().collect();
        findings.retain(|f| {
            if let disko_core::Action::TrashSimilar { reference } = &f.action {
                if selected_paths.iter().any(|p| Path::new(reference).starts_with(Path::new(p))) {
                    storage_skipped.extend(f.paths.iter().map(|path| CleanFailure {
                        path: path.clone(),
                        error: "The reference image is also selected for removal.".into(),
                    }));
                    return false;
                }
            }
            true
        });
        let storage_items: Vec<Finding> = findings.iter().filter(|f| storage_ids.contains(&f.id)).cloned().collect();
        if !storage_items.is_empty() {
            let blocked = disko_apps::storage::recheck(&storage_items);
            findings.retain(|f| {
                let Some((_, why)) = blocked.iter().find(|(id, _)| id == &f.id) else { return true };
                if f.paths.is_empty() {
                    storage_skipped.push(CleanFailure { path: f.title.clone(), error: why.clone() });
                }
                for p in &f.paths {
                    storage_skipped.push(CleanFailure { path: p.clone(), error: why.clone() });
                }
                false
            });
        }
        for f in findings.iter_mut() {
            if trash_ids.contains(&f.id) && !matches!(f.action, disko_core::Action::Trash | disko_core::Action::Inspect | disko_core::Action::Evict | disko_core::Action::TrashSimilar { .. } | disko_core::Action::ClearDownloads) {
                f.action = disko_core::Action::Trash;
                f.safety = disko_core::Safety::Review;
            }
        }
        let is_kept = |p: &str| self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_kept(p);
        let mut result = if findings.is_empty() {
            CleanResult::default()
        } else {
            self.clutter().clean(&findings, &is_kept, &mut |_, _, _| {})
        };
        result.skipped.extend(storage_skipped);
        let procs = if paths.is_empty() { None } else { Some(self.clutter().fresh_procs()) };
        for p in paths {
            // A program that works in a folder would lose it under its feet.
            if let Some(why) = procs.as_ref().and_then(|x| in_use(x, p)) {
                result.skipped.push(CleanFailure { path: p.clone(), error: why });
                continue;
            }
            if is_kept(p) {
                result.skipped.push(CleanFailure { path: p.clone(), error: "On your keep list.".into() });
                continue;
            }
            if let Err(e) = disko_clutter::clean::check_path(Path::new(p)) {
                result.failed.push(CleanFailure { path: p.clone(), error: e });
                continue;
            }
            let bytes = self.engine.size_of(p).map(|n| n.bytes).unwrap_or_else(|| ops::allocated(Path::new(p)));
            match ops::trash(Path::new(p)) {
                Ok(to) => {
                    // Moving to the Trash frees nothing yet: bytes are in `trashed`, not `freed`.
                    result.trashed.push(Trashed { from: p.clone(), to: to.to_string_lossy().into(), bytes });
                }
                Err(e) => result.failed.push(CleanFailure { path: p.clone(), error: e }),
            }
        }
        {
            let mut smap = self.storage.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in &result.removed {
                smap.remove(id);
            }
        }
        if !result.removed.is_empty() {
            disko_apps::storage::invalidate();
            // A clutter finding whose tool command names something just removed from an app page
            // (`simctl delete <udid> …`) would fail now; drop it until the probes see it again.
            let gone_args: HashSet<String> = findings
                .iter()
                .filter(|f| storage_ids.contains(&f.id) && result.removed.contains(&f.id))
                .filter_map(|f| match &f.action {
                    disko_core::Action::Command { argv, .. } => argv.last().cloned(),
                    _ => None,
                })
                .collect();
            if !gone_args.is_empty() {
                let stale: Vec<String> = self
                    .findings
                    .read()
                    .unwrap()
                    .values()
                    .filter(|f| matches!(&f.action, disko_core::Action::Command { argv, .. } if argv.iter().any(|a| gone_args.contains(a))))
                    .map(|f| f.id.clone())
                    .collect();
                self.drop_findings(&stale);
            }
        }
        self.mark_blocked(&findings, &result);
        self.after_removal(&findings, &result);
        // Local snapshots keep what was deleted until macOS drops them: say so, rather than
        // reporting space nobody can see.
        let gained = disko_engine::free_space().saturating_sub(free_before);
        if result.freed > 100_000_000 && gained < result.freed / 2 && self.engine.has_snapshots() {
            result.notes.push("A Time Machine snapshot still holds this space. macOS gives it back by itself: when a running backup finishes, within a day, or when the disk fills up.".into());
        }
        disko_apps::size::invalidate(None);
        result
    }

    /// The Trash as it is now. Its size matters right after something moved there or was put back:
    /// that space isn't free yet.
    fn refresh_trash(&self) {
        let found = disko_clutter::probes::system::trash(&self.clutter());
        if found.is_empty() {
            let old: Vec<String> = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().filter(|f| f.rule == "trash").map(|f| f.id.clone()).collect();
            self.drop_findings(&old);
        }
        self.upsert(found);
    }

    /// Send the free space every second until dropped: a big package store takes minutes to delete.
    fn live_volume(&self) -> impl Drop {
        struct Live(Option<std::sync::mpsc::Sender<()>>, Option<std::thread::JoinHandle<()>>);
        impl Drop for Live {
            fn drop(&mut self) {
                self.0.take();
                if let Some(t) = self.1.take() {
                    let _ = t.join();
                }
            }
        }
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let (engine, emit) = (self.engine.clone(), self.emit.clone());
        let thread = std::thread::Builder::new().name("disko-live-volume".into()).spawn(move || {
            while stopped.recv_timeout(Duration::from_secs(1)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                emit("volume", json!(engine.volume()));
            }
        });
        Live(Some(stop), thread.ok())
    }

    /// Reflect a removal everywhere, immediately.
    fn after_removal(&self, findings: &[Finding], result: &CleanResult) {
        disko_core::trashlog::record(&disko_core::paths::home(), &result.trashed);
        // Copies that shared blocks with what went may be the last ones now.
        {
            let mut measured = self.measured.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut unmeasured = self.unmeasured.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            unmeasured.extend(measured.iter().filter(|(_, m)| m.shared > 0).map(|(id, _)| id.clone()));
            for id in &result.removed {
                measured.remove(id);
                unmeasured.remove(id);
            }
        }
        let mut gone: Vec<String> = result.trashed.iter().map(|t| t.from.clone()).collect();
        gone.extend(result.deleted.iter().cloned());
        for f in findings.iter().filter(|f| result.removed.contains(&f.id)) {
            gone.extend(f.paths.iter().filter(|p| std::fs::symlink_metadata(p).is_err()).cloned());
        }
        gone.sort();
        gone.dedup();
        let changed = self.engine.removed(&gone);
        self.changed(changed);
        self.drop_findings(&result.removed);
        self.on_gone(gone);
        // Things moved to the Trash show up there right away.
        let trash = disko_core::paths::home().join(".Trash").to_string_lossy().to_string();
        let mut refresh: Vec<String> = findings.iter()
            .filter(|f| f.action == disko_core::Action::Evict && result.removed.contains(&f.id))
            .flat_map(|f| f.paths.iter().filter_map(|path| Path::new(path).parent()))
            .map(|path| path.to_string_lossy().into_owned()).collect();
        if !result.trashed.is_empty() {
            refresh.push(trash);
        }
        refresh.sort_unstable();
        refresh.dedup();
        if !refresh.is_empty() {
            let m = self.matchers.clone();
            let changed = self.engine.refresh(&refresh, &*m, &|ev| self.on_event(ev));
            self.changed(changed);
        }
        self.refresh_trash();
        self.flush();
        (self.emit)("volume", json!(self.engine.volume()));
    }

    pub fn undo(&self, trashed: &[Trashed]) -> (usize, Vec<CleanFailure>) {
        let _cleanup = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ok = 0;
        let mut failed = Vec::new();
        let mut dirs = BTreeSet::new();
        for t in trashed {
            match ops::put_back(Path::new(&t.to), Path::new(&t.from)) {
                Ok(()) => {
                    ok += 1;
                    if let Some(parent) = Path::new(&t.from).parent() {
                        dirs.insert(parent.to_string_lossy().to_string());
                    }
                }
                Err(e) => failed.push(CleanFailure { path: t.from.clone(), error: e }),
            }
        }
        dirs.insert(disko_core::paths::home().join(".Trash").to_string_lossy().to_string());
        let dirs: Vec<String> = dirs.into_iter().collect();
        let m = self.matchers.clone();
        let changed = self.engine.refresh(&dirs, &*m, &|ev| self.on_event(ev));
        self.changed(changed);
        self.refresh_trash();
        self.flush();
        (self.emit)("volume", json!(self.engine.volume()));
        (ok, failed)
    }

    pub fn uninstall(&self, paths: &[String]) -> CleanResult {
        let _cleanup = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let u = disko_apps::uninstall(paths);
        let mut r = u.result;
        r.deleted.extend(u.deleted);
        r.notes.extend(u.notes);
        self.after_removal(&[], &r);
        r
    }

    pub fn reset_app(&self, app: &str, paths: &[String]) -> CleanResult {
        let _cleanup = self.cleanup.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_kept = |p: &str| self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_kept(p);
        let result = disko_apps::uninstall::reset(app, paths, &is_kept);
        self.after_removal(&[], &result);
        disko_apps::storage::invalidate();
        result
    }

    /// Remove every Safe finding that isn't busy or root-owned: the one-tap clean (menu bar).
    pub fn clean_safe(&self) -> CleanResult {
        let ids: Vec<String> = self.visible_findings().into_iter().filter(|f| f.safety == Safety::Safe && f.busy.is_none() && !f.admin && !matches!(f.action, Action::Inspect)).map(|f| f.id).collect();
        if ids.is_empty() {
            return CleanResult::default();
        }
        self.clean(&ids, &[], &[])
    }

    // ---------- agent sessions ----------

    /// Delete agent sessions. Codex threads go through `codex delete --force <id>` (Codex keeps
    /// its database right and gives the space back; permanent, like deleting in Codex), then
    /// their images go to the Trash. Everything else goes to the Trash (Undo), through `clean`.
    pub fn delete_sessions(&self, refs: &[SessionRef]) -> CleanResult {
        let home = disko_core::paths::home();
        let codex_root = home.join(".codex");
        let codex = disko_apps::sessions::codex::codex_bin(&home);
        let mut result = CleanResult::default();
        let mut trash: Vec<String> = Vec::new();
        for r in refs {
            let uuid = r.id.len() == 36 && r.id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
            match (&codex, r.tool.as_str()) {
                (Some(bin), "codex") if uuid => {
                    if disko_apps::sessions::codex::writer_active(&codex_root, &r.id) {
                        result.skipped.push(CleanFailure { path: r.id.clone(), error: "Running in Codex".into() });
                        continue;
                    }
                    let before: u64 = r.paths.iter().filter(|p| p.contains("/.codex/sessions/") || p.contains("/.codex/archived_sessions/")).map(|p| ops::allocated(Path::new(p))).sum();
                    match ops::run_command(&[bin.to_string_lossy().to_string(), "delete".into(), "--force".into(), r.id.clone()]) {
                        Ok(()) => {
                            result.removed.push(r.id.clone());
                            result.freed += before + r.db_bytes;
                            result.deleted.extend(r.paths.iter().filter(|p| std::fs::symlink_metadata(p).is_err()).cloned());
                            // What Codex leaves (generated images, attachments) goes to the Trash.
                            trash.extend(r.paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).cloned());
                        }
                        Err(e) => result.failed.push(CleanFailure { path: r.id.clone(), error: format!("Codex couldn't delete it: {e}") }),
                    }
                }
                _ => trash.extend(r.paths.iter().cloned()),
            }
        }
        if !result.deleted.is_empty() {
            self.after_removal(&[], &CleanResult { deleted: result.deleted.clone(), ..Default::default() });
        }
        if !trash.is_empty() {
            let t = self.clean(&[], &[], &trash);
            result.freed += t.freed;
            result.shared += t.shared;
            result.trashed.extend(t.trashed);
            result.failed.extend(t.failed);
            result.skipped.extend(t.skipped);
        }
        disko_apps::size::invalidate(None);
        result
    }

    // ---------- large files, cloud, games ----------

    /// The biggest files you own (see `large.rs`), largest first. Kept files are left out.
    pub fn large_files(&self, min_bytes: u64, limit: usize) -> Vec<crate::large::LargeFile> {
        let home = disko_core::paths::home().to_string_lossy().to_string();
        let roots = vec![home.clone(), "/Users/Shared".to_string()];
        let nodes = self.engine.largest_files_in(&roots, limit * 2, min_bytes, &|p, n| crate::large::skip_dir(p, n, &home));
        let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let nodes: Vec<TreeNode> = nodes.into_iter().filter(|n| !store.is_kept(&n.path)).collect();
        drop(store);
        let mut v = crate::large::rows(nodes, &home);
        v.truncate(limit);
        v
    }

    /// Remove local copies of cloud files (they stay in the cloud). Reported like a clean:
    /// `freed` is what the disk got back, failures per file.
    pub fn offload(&self, paths: &[String]) -> CleanResult {
        let mut r = CleanResult::default();
        let mut dirs = BTreeSet::new();
        // "iCloud Drive" as a whole is every container in Mobile Documents.
        let icloud = disko_core::paths::home().join("Library/Mobile Documents");
        let paths: Vec<String> = paths
            .iter()
            .flat_map(|p| {
                if Path::new(p) == icloud {
                    std::fs::read_dir(&icloud).into_iter().flatten().flatten().map(|e| e.path().to_string_lossy().to_string()).collect::<Vec<_>>()
                } else {
                    vec![p.clone()]
                }
            })
            .collect();
        for p in &paths {
            let path = Path::new(p);
            let before = disko_apps::cloud::local_usage(path).0;
            match ops::offload(path) {
                Ok((_, failed)) => {
                    let after = disko_apps::cloud::local_usage(path).0;
                    r.freed += before.saturating_sub(after);
                    if failed.is_empty() {
                        r.removed.push(p.clone());
                    }
                    r.failed.extend(failed.into_iter().map(|(path, error)| CleanFailure { path, error }));
                }
                Err(e) => r.failed.push(CleanFailure { path: p.clone(), error: e }),
            }
            dirs.insert(path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|| p.clone()));
            dirs.insert(p.clone());
        }
        let dirs: Vec<String> = dirs.into_iter().collect();
        let m = self.matchers.clone();
        let changed = self.engine.refresh(&dirs, &*m, &|ev| self.on_event(ev));
        self.changed(changed);
        self.flush();
        (self.emit)("volume", json!(self.engine.volume()));
        r
    }

    // ---------- memory & routines ----------

    pub fn memory(&self) -> Memory {
        self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).memory()
    }

    pub fn memory_update(&self, op: MemoryOp) -> Result<Memory, String> {
        // Changes made in the app are the user's own.
        let op = match op {
            MemoryOp::SetRoutine { mut routine } => {
                routine.by_agent = false;
                MemoryOp::SetRoutine { routine }
            }
            other => other,
        };
        let m = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply(op)?;
        self.memory_changed();
        Ok(m)
    }

    /// Keep list or rules changed (here or in another process): re-filter and re-match.
    pub fn memory_changed(&self) {
        let (rules, home, mem) = {
            let mut s = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (s.active_rules(), s.home().to_path_buf(), s.memory())
        };
        *self.matchers.learned.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(LearnedMatcher::new(&rules, &home, LEARNED_BASE));
        // Drop findings of rules that no longer exist, add static matches of current ones.
        let ids: Vec<String> = {
            let map = self.findings.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.values().filter(|f| f.rule.starts_with("learned.") || f.rule.starts_with("community.")).map(|f| f.id.clone()).collect()
        };
        self.drop_findings(&ids);
        self.upsert(disko_memory::rules::static_findings(&rules, &home, 200));
        // Re-announce everything so kept items disappear and un-kept ones come back.
        let all = self.all_findings();
        self.upsert(all);
        self.flush();
        (self.emit)("memory", json!(mem));
    }

    pub fn run_routine(&self, id: &str) -> Result<CleanResult, String> {
        let mem = self.memory();
        let routine = mem.routines.iter().find(|r| r.id == id).cloned().ok_or("No such routine.")?;
        Ok(self.run_one_routine(&routine))
    }

    fn run_one_routine(&self, routine: &disko_memory::Routine) -> CleanResult {
        let now = disko_memory::now();
        let all = self.all_findings();
        let picked = {
            let mut s = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            disko_memory::select(&all, routine, now, s.keep())
        };
        // Agent-made routines only move things to the Trash (tool commands still run as such).
        let (ids, trash): (Vec<String>, Vec<String>) = if routine.by_agent {
            let (cmd, rest): (Vec<&Finding>, Vec<&Finding>) = picked.iter().partition(|f| matches!(f.action, disko_core::Action::Command { .. }));
            (cmd.iter().map(|f| f.id.clone()).collect(), rest.iter().map(|f| f.id.clone()).collect())
        } else {
            (picked.iter().map(|f| f.id.clone()).collect(), Vec::new())
        };
        let r = self.clean(&ids, &trash, &[]);
        let _ = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).record_run(&routine.id, now, r.freed);
        (self.emit)("memory", json!(self.memory()));
        r
    }

    fn run_due_routines(&self) {
        // Only with a complete picture: after a scan finished or a fresh snapshot.
        if self.snapshot_age().is_none() {
            return;
        }
        let due = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).due_routines(disko_memory::now());
        for r in due {
            let res = self.run_one_routine(&r);
            if res.freed > 0 {
                (self.emit)("routine:ran", json!({ "id": r.id, "title": r.title, "freed": res.freed }));
            }
        }
    }
}

/// A program runs from this folder or works in it.
fn in_use(procs: &disko_clutter::procs::Procs, path: &str) -> Option<String> {
    let p = Path::new(path);
    procs.cwd_inside(p).or_else(|| procs.exe_inside(p)).map(|x| format!("{} is using it", disko_clutter::procs::who(x)))
}

/// One session to delete (from the Agents page).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct SessionRef {
    pub tool: String,
    pub id: String,
    #[serde(default)]
    pub paths: Vec<String>,
    /// Of its size, what sits in the tool's database (reported as freed after a native delete).
    #[serde(default)]
    pub db_bytes: u64,
}

/// The one Hub of this process (for code paths that only have `&Hub`).
pub static HUB: Mutex<Option<std::sync::Weak<Hub>>> = Mutex::new(None);

pub fn create(emit: Emit, headless: bool) -> Arc<Hub> {
    let hub = Hub::new(emit, headless);
    *HUB.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(&hub));
    hub
}

#[cfg(test)]
mod tests {
    use super::Measured;

    #[test]
    fn measures_again_only_when_it_matters() {
        let m = Measured { shown: 100, shared: 40, at: 1_000_000 };
        assert!(!m.stale(100, 1_000_000 + 3600), "nothing changed");
        assert!(!m.stale(120, 1_000_000 + 60), "changing right now");
        assert!(m.stale(120, 1_000_000 + 601), "changed a while ago");
        assert!(m.stale(100, 1_000_000 + 86_400), "a day old");
        assert!(m.stale(100, 999_000), "the clock went back");
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Measured>(&json).unwrap(), m);
    }
}
