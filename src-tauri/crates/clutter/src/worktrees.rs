//! Every Git worktree on the disk, and what you'd lose by removing it.
//!
//! Coding agents make one per task and rarely clean up. Git itself keeps the list: each linked
//! worktree has a folder in `<repo>/.git/worktrees/`, whose `gitdir` file says where the checkout
//! is. The scan already knows those folders, so none is missed whatever tool made it.
//!
//! A worktree is *finished* only when Git has all of it: merged into the main branch, no changed
//! or untracked files, no ignored files that aren't build output, not locked, nobody working in
//! it for a day. Those become findings removed by `git worktree remove`, which checks again and
//! refuses if anything would be lost. The branch and its commits always stay in the repository.

use crate::finding::{make, FindingExt};
use crate::procs::who;
use crate::util::{ago, du, exists, mtime, name_of, now, run, s, Size, DAY};
use crate::Clutter;
use disko_core::{Category, Finding, Safety};
use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const RULE: &str = "agents.worktree";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Merged and nothing in it that isn't in Git: can go.
    Finished,
    /// Someone worked in it within a day, or a program runs in it.
    Active,
    /// Changed, untracked or ignored files that exist nowhere else.
    Unsaved,
    /// Commits no remote and no main branch has.
    Unpushed,
    /// Pushed, but not in the main branch.
    Unmerged,
    /// Locked with `git worktree lock`, or Git couldn't say.
    Kept,
}

#[derive(Debug, Clone, Serialize)]
pub struct Worktree {
    pub path: String,
    /// The branch, or the folder name when no branch is checked out.
    pub name: String,
    pub repo: String,
    pub repo_name: String,
    /// The app that made it, when its folder says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used: Option<i64>,
    pub state: State,
    /// Why, in a few words: "3 changed files", "In main".
    pub note: String,
    /// The finding that removes it (finished ones only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<String>,
}

/// Ignored files that a build, an editor or a project generator makes again.
const REBUILT: &[&str] = &[
    "node_modules", ".build", "build", "dist", "out", "target", "DerivedData", ".next", ".nuxt", ".turbo", ".vite", ".svelte-kit", ".astro", ".parcel-cache", ".cache", ".expo", ".wrangler",
    ".swiftpm", "Pods", ".gradle", "__pycache__", ".venv", "venv", ".pytest_cache", ".ruff_cache", ".mypy_cache", "coverage", ".DS_Store", "xcuserdata", "Info.plist", "next-env.d.ts",
];
const REBUILT_EXT: &[&str] = &["pyc", "log", "tsbuildinfo", "xcuserstate", "xcodeproj", "o"];

fn rebuilt(path: &str) -> bool {
    let p = Path::new(path.trim_end_matches('/'));
    p.components().any(|c| REBUILT.contains(&c.as_os_str().to_string_lossy().as_ref())) || p.extension().is_some_and(|e| REBUILT_EXT.contains(&e.to_string_lossy().as_ref()))
}

/// Read-only Git: takes no locks and starts no file-system monitor.
fn git(c: &Clutter, dir: &Path, args: &[&str]) -> Option<String> {
    let d = s(dir);
    let mut a = vec!["--no-optional-locks", "-c", "core.fsmonitor=false", "-c", "core.quotePath=false", "-C", &d];
    a.extend_from_slice(args);
    run(Path::new("/usr/bin/git"), &a, &c.env.home, Duration::from_secs(20)).map(|o| o.trim_end().to_string())
}

fn tool_of(path: &str) -> Option<&'static str> {
    [("/.t3/worktrees/", "T3 Code"), ("/.codex/worktrees/", "Codex"), ("/.claude/worktrees/", "Claude Code"), ("/.cursor/worktrees/", "Cursor"), ("/conductor/", "Conductor")]
        .into_iter()
        .find(|(k, _)| path.contains(k))
        .map(|(_, t)| t)
}

/// The branch finished work ends up in: what the remote calls its default, else main or master.
fn main_ref(c: &Clutter, repo: &Path) -> Option<String> {
    if let Some(r) = git(c, repo, &["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"]).filter(|r| !r.is_empty()) {
        return Some(r);
    }
    let remote = git(c, repo, &["remote"]).is_some_and(|r| !r.is_empty());
    let names: &[&str] = if remote { &["origin/main", "origin/master"] } else { &["main", "master"] };
    names.iter().find(|n| git(c, repo, &["rev-parse", "-q", "--verify", &format!("{n}^{{commit}}")]).is_some()).map(|n| n.to_string())
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Look at every worktree in `lists` (`<repo>/.git/worktrees` folders). `size` answers from the
/// scan's index when it can.
pub fn find(c: &Clutter, lists: &[PathBuf], size: &(dyn Fn(&Path) -> Option<Size> + Sync)) -> Vec<Worktree> {
    let procs = c.procs();
    // (repository, its main branch, Git's folder for one worktree)
    let jobs: Vec<(PathBuf, Option<String>, PathBuf)> = lists
        .par_iter()
        .flat_map_iter(|list| {
            let git_dir = list.parent().unwrap_or(list);
            let repo = if git_dir.file_name().is_some_and(|n| n == ".git") { git_dir.parent().unwrap_or(git_dir) } else { git_dir };
            let entries = crate::util::child_dirs(list);
            let main = if entries.is_empty() { None } else { main_ref(c, repo) };
            entries.into_iter().map(|e| (repo.to_path_buf(), main.clone(), e)).collect::<Vec<_>>()
        })
        .collect();
    let mut out: Vec<Worktree> = jobs
        .par_iter()
        .filter_map(|(repo, main, admin)| {
            let link = std::fs::read_to_string(admin.join("gitdir")).ok()?;
            let path = Path::new(link.trim()).parent()?.to_path_buf();
            if !path.is_absolute() || !exists(&path.join(".git")) || !c.env.readable(&path) {
                return None; // the checkout is already gone (`git worktree prune` tidies the entry)
            }
            let sz = size(&path).unwrap_or_else(|| du(&path));
            let used = [admin.join("HEAD"), admin.join("logs/HEAD")].iter().filter_map(|p| mtime(p)).max().max(sz.newest);
            let busy = procs.cwd_inside(&path).or_else(|| procs.exe_inside(&path)).map(|p| format!("{} is using it", who(p)));
            let branch = git(c, &path, &["symbolic-ref", "-q", "--short", "HEAD"]).filter(|b| !b.is_empty());
            let (state, note) = state(c, &path, admin, main.as_deref(), busy, used);
            let p = s(&path);
            Some(Worktree {
                name: branch.unwrap_or_else(|| name_of(&path)),
                repo: s(repo),
                repo_name: name_of(repo).trim_end_matches(".git").to_string(),
                tool: tool_of(&p),
                bytes: sz.bytes,
                last_used: used,
                state,
                note,
                finding: None,
                path: p,
            })
        })
        .collect();
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    for w in out.iter_mut() {
        w.finding = finding(w).map(|f| f.id);
    }
    out
}

fn state(c: &Clutter, path: &Path, admin: &Path, main: Option<&str>, busy: Option<String>, used: Option<i64>) -> (State, String) {
    if let Some(b) = busy {
        return (State::Active, b);
    }
    if exists(&admin.join("locked")) {
        return (State::Kept, "Locked in Git".into());
    }
    let Some(st) = git(c, path, &["status", "--porcelain=v1", "--untracked-files=normal", "--ignored=matching"]) else {
        return (State::Kept, "Git couldn’t read it".into());
    };
    let changed = st.lines().filter(|l| !l.is_empty() && !l.starts_with("!! ")).count();
    if changed > 0 {
        return (State::Unsaved, plural(changed, "unsaved change"));
    }
    if let Some(only) = st.lines().filter_map(|l| l.strip_prefix("!! ")).find(|p| !rebuilt(p)) {
        return (State::Unsaved, format!("{} is only here", only.trim_end_matches('/')));
    }
    let merged = main.is_some_and(|m| git(c, path, &["merge-base", "--is-ancestor", "HEAD", m]).is_some());
    if !merged {
        let ahead = git(c, path, &["rev-list", "--count", "HEAD", "--not", "--remotes"]).and_then(|n| n.parse::<usize>().ok());
        return match ahead {
            Some(0) => (State::Unmerged, "Pushed, not merged".into()),
            Some(n) => (State::Unpushed, format!("{} not pushed", plural(n, "commit"))),
            None => (State::Kept, "Git couldn’t read it".into()),
        };
    }
    if used.is_none_or(|t| now() - t < DAY) {
        return (State::Active, "Used in the last day".into());
    }
    (State::Finished, format!("In {}, nothing unsaved", main.unwrap_or("main").trim_start_matches("origin/")))
}

/// The finding that removes a finished worktree the way Git wants it.
fn finding(w: &Worktree) -> Option<Finding> {
    if w.state != State::Finished {
        return None;
    }
    let size = Size { bytes: w.bytes, files: 0, newest: w.last_used };
    Some(
        make(RULE, Category::AgentData, format!("{} · {}", w.repo_name, w.name), "branch", vec![w.path.clone()], size, Safety::Review, false, format!("{}. Last used {}. Only this extra checkout goes; the branch and its commits stay in {}.", w.note, ago(w.last_used), w.repo_name))
            .detail(w.tool.map(|t| format!("{t} worktree")).unwrap_or_else(|| "worktree".into()))
            .command(&["/usr/bin/git", "-C", &w.repo, "worktree", "remove", &w.path], "git worktree remove"),
    )
}

/// Looked at once more right before removing: why it has to stay after all. Git refuses changed and
/// untracked files itself, but not ignored ones.
pub fn blocked(c: &Clutter, f: &Finding) -> Option<String> {
    let path = PathBuf::from(f.paths.first()?);
    let Some(admin) = std::fs::read_to_string(path.join(".git")).ok().and_then(|t| t.trim().strip_prefix("gitdir:").map(|d| PathBuf::from(d.trim()))) else {
        return Some("No longer a Git worktree".into());
    };
    // <repo>/.git/worktrees/<name>
    let main = admin.ancestors().nth(2).and_then(|git_dir| main_ref(c, git_dir));
    let used = [admin.join("HEAD"), admin.join("logs/HEAD")].iter().filter_map(|p| mtime(p)).max();
    match state(c, &path, &admin, main.as_deref(), None, used) {
        (State::Finished, _) => None,
        (_, why) => Some(why),
    }
}

pub fn findings(list: &[Worktree]) -> Vec<Finding> {
    list.iter().filter_map(finding).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procs::Procs;
    use crate::Env;

    fn g(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("/usr/bin/git").arg("-C").arg(dir).args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"]).args(args).output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    fn age(path: &Path, days: i64) {
        let t = std::time::SystemTime::now() - Duration::from_secs((days * DAY) as u64);
        std::fs::File::open(path).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn only_work_that_is_all_in_git_is_finished() {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("disko-worktrees-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, repo, bare) = (root.join("home"), root.join("home/app"), root.join("remote.git"));
        std::fs::create_dir_all(&repo).unwrap();
        g(&root, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        g(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join(".gitignore"), "node_modules\n.env\n").unwrap();
        g(&repo, &["add", "."]);
        g(&repo, &["commit", "-qm", "one"]);
        g(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
        g(&repo, &["push", "-qu", "origin", "main"]);
        let wt = |n: &str| home.join(".t3/worktrees/app").join(n);
        for n in ["done", "fresh", "dirty", "secret", "ahead", "pushed", "gone"] {
            g(&repo, &["worktree", "add", "-q", "-b", n, wt(n).to_str().unwrap()]);
        }
        std::fs::create_dir_all(wt("done").join("node_modules/x")).unwrap();
        std::fs::write(wt("dirty").join("new.txt"), "x").unwrap();
        std::fs::write(wt("secret").join(".env"), "KEY=1").unwrap();
        g(&wt("ahead"), &["commit", "-q", "--allow-empty", "-m", "two"]);
        g(&wt("pushed"), &["commit", "-q", "--allow-empty", "-m", "three"]);
        g(&wt("pushed"), &["push", "-q", "origin", "pushed"]);
        std::fs::remove_dir_all(wt("gone")).unwrap();
        let lists = [repo.join(".git/worktrees")];
        for n in ["done", "dirty", "secret", "ahead", "pushed"] {
            age(&lists[0].join(n).join("HEAD"), 3);
            age(&lists[0].join(n).join("logs/HEAD"), 3);
        }
        let c = Clutter::with_env(Env::fixture(home.clone(), root.clone()), vec![], Some(Procs { list: vec![], complete: true }), None);
        let old = now() - 3 * DAY;
        let size = |p: &Path| Some(Size { bytes: 1000, files: 1, newest: (!p.ends_with("fresh")).then_some(old) });
        let list = find(&c, &lists, &size);
        let of = |n: &str| list.iter().find(|w| w.name == n).map(|w| (w.state, w.note.as_str()));
        assert_eq!(of("done"), Some((State::Finished, "In main, nothing unsaved")));
        assert_eq!(of("fresh").unwrap().0, State::Active);
        assert_eq!(of("dirty"), Some((State::Unsaved, "1 unsaved change")));
        assert_eq!(of("secret"), Some((State::Unsaved, ".env is only here")));
        assert_eq!(of("ahead"), Some((State::Unpushed, "1 commit not pushed")));
        assert_eq!(of("pushed"), Some((State::Unmerged, "Pushed, not merged")));
        assert_eq!(of("gone"), None);
        assert_eq!((list[0].repo_name.as_str(), list[0].tool), ("app", Some("T3 Code")));

        // Only the finished one can be removed, and cleaning it leaves the branch.
        let f = findings(&list);
        assert_eq!(f.iter().map(|f| f.paths[0].clone()).collect::<Vec<_>>(), vec![s(&wt("done"))]);
        assert_eq!(list.iter().filter(|w| w.finding.is_some()).count(), 1);
        // An ignored file that appeared since then keeps it; Git alone would delete that.
        std::fs::write(wt("done").join(".env"), "KEY=2").unwrap();
        let r = c.clean(&f, &|_| false, &mut |_, _, _| {});
        assert_eq!((r.removed.len(), r.skipped[0].error.as_str()), (0, ".env is only here"));
        std::fs::remove_file(wt("done").join(".env")).unwrap();
        let r = c.clean(&f, &|_| false, &mut |_, _, _| {});
        assert_eq!((r.removed.len(), r.failed.len()), (1, 0), "{r:?}");
        assert!(!wt("done").exists() && wt("dirty").exists());
        g(&repo, &["rev-parse", "--verify", "done"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
