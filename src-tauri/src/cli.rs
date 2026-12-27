//! `disko <command>`: Disko from the terminal. Reads the app's last scan (scans first when
//! there's none), so answers come in a second. Removing follows the same rules as agents over
//! MCP: things go to the Trash (or the owning tool cleans up), never deleted permanently; the
//! keep list, protected paths and in-use items are skipped.

use crate::backend::HubBackend;
use crate::hub;
use disko_memory::fmt_bytes;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Arc;

pub const COMMANDS: &[&str] = &["status", "changes", "added", "worktrees", "clutter", "large", "cloud", "games", "explain", "clean", "offload", "help"];

const HELP: &str = "disko: get your Mac back to factory fresh

  disko                     disk at a glance and the biggest clutter
  disko changes             what grew in the last days
  disko added [--hours 24]  the things that arrived lately, largest first
  disko worktrees           every Git worktree, and which are finished
  disko clutter             everything Disko suggests removing, with ids
  disko large [--min 500MB] your biggest files
  disko cloud               iCloud Drive, Google Drive & co.: what's downloaded
  disko games               Steam games and CrossOver bottles
  disko explain <path>      everything Disko knows about a path
  disko clean <id|path>...  move to the Trash (or let the owning tool clean up)
  disko offload <path>...   keep a cloud file only in the cloud, free the local copy

Options: --json (machine-readable), --dry-run (clean: only show what would happen),
--limit N. Results are from Disko's last scan; open Disko to keep them current.";

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// Positional arguments after the command (flags and their values left out).
fn positional(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args.iter().skip(1) {
        if skip {
            skip = false;
            continue;
        }
        if a == "--min" || a == "--limit" || a == "--hours" {
            skip = true;
            continue;
        }
        if a.starts_with("--") {
            continue;
        }
        out.push(a.clone());
    }
    out
}

/// "500MB", "2GB", "100m", "1048576" → bytes.
pub fn parse_size(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(t.len());
    let (n, unit) = t.split_at(split);
    let n: f64 = n.parse().ok()?;
    let mul = match unit.trim().trim_end_matches('b') {
        "" => 1.0,
        "k" => 1e3,
        "m" => 1e6,
        "g" => 1e9,
        "t" => 1e12,
        _ => return None,
    };
    Some((n * mul) as u64)
}

fn abs(p: &str) -> String {
    let home = disko_core::paths::home();
    let path = if p == "~" {
        home
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else if p.starts_with('/') {
        std::path::PathBuf::from(p)
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    path.to_string_lossy().trim_end_matches('/').to_string()
}

fn short(p: &str) -> String {
    disko_core::paths::short(p)
}

fn age(t: Option<i64>) -> String {
    let Some(t) = t else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - t).max(0) / 86400;
    match d {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{d} days ago"),
        60..=729 => format!("{} months ago", d / 30),
        _ => format!("{} years ago", d / 365),
    }
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// Run one command; the process exit code.
pub fn run(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("status");
    if cmd == "help" || flag(args, "--help") || flag(args, "-h") {
        println!("{HELP}");
        return 0;
    }
    let json = flag(args, "--json");
    let limit: usize = opt(args, "--limit").and_then(|n| n.parse().ok()).unwrap_or(0);

    let emit: hub::Emit = Arc::new(|_, _| {});
    let hub = hub::create(emit, true);
    let quiet = json;
    hub.start_blocking(&|p| {
        if !quiet && p.phase == "walk" {
            eprint!("\rScanning… {:>3}%  {} files", (p.fraction * 100.0) as u32, p.files);
            let _ = std::io::stderr().flush();
        }
    });
    if !json && hub.progress().phase == "done" {
        eprintln!();
    }
    // Sizes shown must be what cleaning gives back; the other commands don't list any.
    if matches!(cmd, "status" | "clutter") {
        hub.measure_pending(8);
    }
    let server = disko_mcp::Server::with_default_store(Arc::new(HubBackend(hub.clone())));
    let code = match cmd {
        "status" => status(&hub, &server, json),
        "clutter" => clutter(&server, json, if limit > 0 { limit } else { 60 }),
        "changes" => changes(&hub, json),
        "added" => added(&hub, json, opt(args, "--hours").and_then(|h| h.parse().ok()).unwrap_or(24), if limit > 0 { limit } else { 40 }),
        "worktrees" => worktrees(&hub, json),
        "large" => {
            let min = opt(args, "--min").and_then(parse_size).unwrap_or(100_000_000);
            large(&hub, json, min, if limit > 0 { limit } else { 40 })
        }
        "cloud" => cloud(json),
        "games" => games(json),
        "explain" => match positional(args).first() {
            Some(p) => tool(&server, "explain", json!({ "path": abs(p) }), true),
            None => usage("disko explain <path>"),
        },
        "clean" => {
            let (ids, paths): (Vec<String>, Vec<String>) = positional(args).into_iter().partition(|a| a.contains(':') && !a.starts_with('/') && !a.starts_with('~') && !a.starts_with('.'));
            if ids.is_empty() && paths.is_empty() {
                return usage("disko clean <finding id | path>...   (ids from `disko clutter`)");
            }
            let paths: Vec<String> = paths.iter().map(|p| abs(p)).collect();
            clean(&server, json!({ "ids": ids, "paths": paths, "dry_run": flag(args, "--dry-run") }), json)
        }
        "offload" => {
            let paths: Vec<String> = positional(args).iter().map(|p| abs(p)).collect();
            if paths.is_empty() {
                return usage("disko offload <path in iCloud Drive or a cloud folder>...");
            }
            offload(&hub, &paths, json)
        }
        other => {
            eprintln!("disko: unknown command `{other}`. Try `disko help`.");
            2
        }
    };
    if hub.progress().phase == "done" {
        let _ = hub.engine.save_snapshot();
    }
    code
}

fn usage(u: &str) -> i32 {
    eprintln!("usage: {u}");
    2
}

fn tool(server: &disko_mcp::Server, name: &str, args: Value, _json: bool) -> i32 {
    match server.call_tool(name, &args) {
        Ok(v) => {
            print_json(&v);
            0
        }
        Err(e) => {
            eprintln!("disko: {e}");
            1
        }
    }
}

fn status(hub: &hub::Hub, server: &disko_mcp::Server, json: bool) -> i32 {
    if json {
        return tool(server, "overview", json!({}), true);
    }
    let v = hub.volume();
    let findings = hub.visible_findings();
    let ready: u64 = findings.iter().filter(|f| f.busy.is_none()).map(|f| f.bytes).sum();
    println!("{}  {} free of {}", v.name, fmt_bytes(v.free), fmt_bytes(v.total));
    println!("Ready to clean: {}", fmt_bytes(ready));
    let mut top: Vec<_> = findings.iter().filter(|f| f.busy.is_none()).collect();
    top.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    if !top.is_empty() {
        println!();
        for f in top.iter().take(8) {
            println!("  {:>9}  {}", fmt_bytes(f.bytes), f.title);
        }
        println!("\n`disko clutter` for everything, `disko clean <id>` to remove.");
    }
    if let Some(a) = hub.snapshot_age() {
        if a.as_secs() > 3600 {
            eprintln!("(From Disko's scan {}. Open Disko to update it.)", age(Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) - a.as_secs() as i64)));
        }
    }
    0
}

fn clutter(server: &disko_mcp::Server, json: bool, limit: usize) -> i32 {
    let v = match server.call_tool("clutter", &json!({ "limit": limit, "min_bytes": 1_000_000 })) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("disko: {e}");
            return 1;
        }
    };
    if json {
        print_json(&v);
        return 0;
    }
    let items = v.get("findings").and_then(Value::as_array).cloned().unwrap_or_default();
    if items.is_empty() {
        println!("Nothing to clean. Factory fresh.");
        return 0;
    }
    for it in &items {
        let size = it.get("size").and_then(Value::as_str).unwrap_or("");
        let title = it.get("title").and_then(Value::as_str).unwrap_or("");
        let id = it.get("id").and_then(Value::as_str).unwrap_or("");
        let how = it.get("action").and_then(Value::as_str).unwrap_or("");
        let busy = it.get("busy").and_then(Value::as_str).map(|b| format!("  ({b})")).unwrap_or_default();
        println!("{:>9}  {}  [{}]{}\n           {}", size, title, how, busy, id);
    }
    0
}

fn changes(hub: &hub::Hub, json: bool) -> i32 {
    let c = hub.changes();
    if json {
        print_json(&json!(c));
        return 0;
    }
    if c.periods.is_empty() {
        println!("Nothing to compare with yet. Open Disko once; it takes notes from then on.");
        return 0;
    }
    for p in &c.periods {
        println!("Last {}: {} more{}", if p.days == 1 { "24 hours".into() } else { format!("{} days", p.days) }, fmt_bytes(p.grew), if p.estimated { " (from file dates)" } else { "" });
        for r in p.rows.iter().take(12) {
            let can = if r.removable > 0 { format!("  {} can go", fmt_bytes(r.removable)) } else { String::new() };
            println!("  {:>9}  {}  {}{}", format!("+{}", fmt_bytes(r.grew)), r.title, short(&r.path), can);
        }
        println!();
    }
    0
}

fn added(hub: &hub::Hub, json: bool, hours: i64, limit: usize) -> i32 {
    let now = disko_memory::now();
    let rows = hub.added(now - hours.max(1) * 3600, now + 3600);
    if json {
        print_json(&json!(rows));
        return 0;
    }
    println!("Added in the last {hours} hours and still there: {}", fmt_bytes(rows.iter().map(|r| r.added).sum()));
    for r in rows.iter().take(limit) {
        println!("  {:>9}  {}  {}  {}{}", format!("+{}", fmt_bytes(r.added)), age(Some(r.at)), r.title, short(&r.path), r.note.as_ref().map(|n| format!("  ({n})")).unwrap_or_default());
    }
    0
}

fn worktrees(hub: &hub::Hub, json: bool) -> i32 {
    let list = hub.worktrees();
    if json {
        print_json(&json!(list));
        return 0;
    }
    for w in &list {
        println!("{:>9}  {} · {}  {}{}", fmt_bytes(w.bytes), w.repo_name, w.name, w.note, w.finding.as_ref().map(|id| format!("\n           {id}")).unwrap_or_default());
    }
    let done: Vec<_> = list.iter().filter(|w| w.finding.is_some()).collect();
    println!("\n{} worktrees, {} finished ({}). `disko clean <id>` removes one; its branch stays.", list.len(), done.len(), fmt_bytes(done.iter().map(|w| w.bytes).sum()));
    0
}

fn large(hub: &hub::Hub, json: bool, min: u64, limit: usize) -> i32 {
    let rows = hub.large_files(min, limit);
    if json {
        print_json(&json!(rows));
        return 0;
    }
    if rows.is_empty() {
        println!("No files of {} or more.", fmt_bytes(min));
        return 0;
    }
    for r in &rows {
        let when = age(r.opened.or(r.modified));
        let cloud = if r.cloud { "  ☁ can offload" } else { "" };
        println!("{:>9}  {}  {}{}", fmt_bytes(r.bytes), short(&r.path), when, cloud);
    }
    0
}

fn cloud(json: bool) -> i32 {
    let places = disko_apps::cloud::places();
    if json {
        print_json(&json!(places));
        return 0;
    }
    if places.is_empty() {
        println!("No iCloud Drive, cloud folders or Photos library found.");
        return 0;
    }
    for p in &places {
        let who = p.account.as_deref().map(|a| format!(" ({a})")).unwrap_or_default();
        println!("{}{}: {} on this Mac{}", p.title, who, fmt_bytes(p.local_bytes), if p.cloud_bytes > 0 { format!(", {} only in the cloud", fmt_bytes(p.cloud_bytes)) } else { String::new() });
        if !p.can_offload {
            if let Some(n) = &p.note {
                println!("    {n}");
            }
        }
        for it in p.items.iter().take(6) {
            println!("  {:>9}  {}", fmt_bytes(it.local_bytes), short(&it.path));
        }
    }
    println!("\n`disko offload <path>` keeps a file only in the cloud.");
    0
}

fn games(json: bool) -> i32 {
    let g = disko_apps::launchers::games();
    if json {
        print_json(&json!(g));
        return 0;
    }
    if g.is_empty() {
        println!("No Steam games or CrossOver bottles.");
        return 0;
    }
    for x in &g {
        let how = match &x.uninstall_url {
            Some(_) => format!("uninstall in {}", x.launcher_name),
            None => "disko clean <path>".into(),
        };
        println!("{:>9}  {} ({})  {}  [{}]", fmt_bytes(x.bytes), x.name, x.launcher_name, age(x.last_used), how);
    }
    0
}

fn clean(server: &disko_mcp::Server, args: Value, json: bool) -> i32 {
    let v = match server.call_tool("clean", &args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("disko: {e}");
            return 1;
        }
    };
    if json {
        print_json(&v);
        return 0;
    }
    let rows = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let st = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(plan) = v.get("would_clean").and_then(Value::as_array) {
        for p in plan {
            let what = if st(p, "path").is_empty() { st(p, "title") } else { short(&st(p, "path")) };
            println!("  would {}: {}", st(p, "how"), what);
        }
        if plan.is_empty() {
            println!("Nothing to clean.");
        }
    } else {
        let trashed = rows("trashed");
        for t in &trashed {
            println!("  {:>9}  {} → Trash", st(t, "size"), short(&st(t, "from")));
        }
        let freed = v.get("freed_bytes").and_then(Value::as_u64).unwrap_or(0);
        if freed > 0 {
            println!("Freed {}.", fmt_bytes(freed));
        }
        if !trashed.is_empty() {
            println!("Put back with Finder › Put Back. They still use space until you empty the Trash.");
        }
    }
    for f in rows("failed") {
        println!("  failed: {}: {}", short(&st(&f, "path")), st(&f, "error"));
    }
    for f in rows("skipped") {
        println!("  skipped: {}", f.as_str().map(String::from).unwrap_or_else(|| format!("{}: {}", short(&st(&f, "item")), st(&f, "why"))));
    }
    if rows("failed").is_empty() { 0 } else { 1 }
}

fn offload(hub: &hub::Hub, paths: &[String], json: bool) -> i32 {
    let r = hub.offload(paths);
    if json {
        print_json(&json!(r));
    } else {
        println!("Freed {} (still in the cloud).", fmt_bytes(r.freed));
        for f in r.failed.iter().take(10) {
            println!("  stayed: {}: {}", short(&f.path), f.error);
        }
    }
    if r.failed.is_empty() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_size("500MB"), Some(500_000_000));
        assert_eq!(parse_size("2g"), Some(2_000_000_000));
        assert_eq!(parse_size("1.5GB"), Some(1_500_000_000));
        assert_eq!(parse_size("123"), Some(123));
        assert_eq!(parse_size("lots"), None);
    }

    #[test]
    fn positionals_skip_flags() {
        let a: Vec<String> = ["large", "--min", "1GB", "x", "--json"].iter().map(|s| s.to_string()).collect();
        assert_eq!(positional(&a), vec!["x".to_string()]);
    }
}
