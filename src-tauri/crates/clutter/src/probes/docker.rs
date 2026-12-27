//! Docker / OrbStack / Kiri: BuildKit cache (Docker's own and that of `buildx` builders), unused
//! images, and disk space Kiri's machine no longer needs, measured by the tools themselves. Only looked at
//! when the engine is already running (asking would start a stopped VM): Docker, OrbStack, Colima, Kiri.

use crate::finding::{make, FindingExt};
use crate::util::{run, s, tool, Size};
use crate::Clutter;
use disko_core::{Category, Finding, Safety};
use std::time::Duration;

/// "17.12GB (100%)" → bytes.
pub fn parse_size(t: &str) -> u64 {
    let t = t.split_whitespace().next().unwrap_or("").trim();
    let idx = t.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(t.len());
    let (num, unit) = t.split_at(idx);
    let n: f64 = num.parse().unwrap_or(0.0);
    let mult = match unit.to_ascii_lowercase().as_str() {
        "kb" | "k" => 1e3,
        "mb" | "m" => 1e6,
        "gb" | "g" => 1e9,
        "tb" | "t" => 1e12,
        _ => 1.0,
    };
    (n * mult) as u64
}

const WORTH: u64 = 50 * 1024 * 1024;

/// `buildx` builders keep their cache in a volume `buildx_buildkit_<builder><node>_state`, which
/// `docker system df` counts as a volume in use, never as build cache. (builder, bytes)
fn builders(volumes: &str) -> Vec<(String, u64)> {
    let list: Vec<serde_json::Value> = serde_json::from_str(volumes.trim()).unwrap_or_default();
    let mut sum = std::collections::BTreeMap::<String, u64>::new();
    for v in &list {
        let Some(node) = v["Name"].as_str().and_then(|n| n.strip_prefix("buildx_buildkit_")).and_then(|n| n.strip_suffix("_state")) else { continue };
        let builder = node.trim_end_matches(|c: char| c.is_ascii_digit());
        if !builder.is_empty() {
            *sum.entry(builder.to_string()).or_default() += parse_size(v["Size"].as_str().unwrap_or("0"));
        }
    }
    sum.into_iter().filter(|(_, b)| *b >= WORTH).collect()
}

/// "Taken on macOS   13.8 GB   4.9 GB reclaimable" → bytes.
fn reclaimable(status: &str) -> u64 {
    let Some(before) = status.lines().find_map(|l| l.trim_end().strip_suffix("reclaimable")) else { return 0 };
    let words: Vec<&str> = before.split_whitespace().collect();
    match words[..] {
        [.., n, unit] => parse_size(&format!("{n}{unit}")),
        _ => 0,
    }
}

/// Kiri's disk image keeps the space of removed images and caches until Kiri hands it back.
fn kiri(c: &Clutter) -> Option<Finding> {
    let bin = std::path::PathBuf::from("/Applications/Kiri.app/Contents/MacOS/kiri");
    if !bin.is_file() || c.procs().app_named("Kiri").is_none() {
        return None;
    }
    let bytes = reclaimable(&run(&bin, &["storage", "status"], &c.env.home, Duration::from_secs(20))?);
    (bytes >= WORTH).then(|| {
        make("containers.vm-space", Category::Containers, "Unused space in Kiri", "docker", vec![], Size { bytes, files: 0, newest: None }, Safety::Safe, true, "Kiri’s disk still holds the space of images and caches that are gone. Kiri hands it back.")
            .keyed("kiri:space")
            .detail("kiri storage reclaim")
            .command(&[&s(&bin), "storage", "reclaim"], "kiri storage reclaim")
    })
}

pub fn probe(c: &Clutter) -> Vec<Finding> {
    if !c.env.tools {
        return vec![];
    }
    let procs = c.procs();
    let up = procs.list.iter().any(|p| p.exe.contains("OrbStack") || p.exe.contains("/Kiri.app/") || p.name == "com.docker.backend" || p.name == "dockerd" || p.exe.contains("colima") || p.name == "com.docker.virtualization");
    if !up {
        return vec![];
    }
    let Some(docker) = tool(&c.env.home, "docker") else { return vec![] };
    let Some(out) = run(&docker, &["system", "df", "--format", "{{json .}}"], &c.env.home, Duration::from_secs(20)) else { return vec![] };
    let mut found = vec![];
    if let Some(v) = run(&docker, &["system", "df", "-v", "--format", "{{json .Volumes}}"], &c.env.home, Duration::from_secs(20)) {
        for (builder, bytes) in builders(&v) {
            let label = format!("docker buildx prune -af --builder {builder}");
            found.push(
                make("containers.builder-cache", Category::Containers, format!("Build cache of {builder}"), "docker", vec![], Size { bytes, files: 0, newest: None }, Safety::Safe, true, "Layers a buildx builder kept from earlier image builds; the next build redoes changed steps.")
                    .keyed(&format!("builder:{builder}"))
                    .detail("docker buildx prune")
                    .command(&[&s(&docker), "buildx", "prune", "-af", "--builder", &builder], &label),
            );
        }
    }
    if let Some(f) = kiri(c) {
        found.push(f);
    }
    for line in out.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let reclaim = parse_size(v["Reclaimable"].as_str().unwrap_or("0"));
        if reclaim < WORTH {
            continue;
        }
        let (rule, title, why, args, safety): (&str, &str, &str, &[&str], Safety) = match v["Type"].as_str().unwrap_or("") {
            "Build Cache" => ("containers.build-cache", "Docker build cache", "Layers BuildKit kept from earlier image builds; the next build redoes changed steps.", &["builder", "prune", "-af"], Safety::Safe),
            "Images" => ("containers.images", "Unused Docker images", "Images no container uses. Pulled images come back with docker pull; ones you built and never pushed don't.", &["image", "prune", "-af"], Safety::Review),
            _ => continue, // containers and volumes hold state: never
        };
        let mut argv = vec![s(&docker)];
        argv.extend(args.iter().map(|a| a.to_string()));
        let argv: Vec<&str> = argv.iter().map(|a| a.as_str()).collect();
        found.push(
            make(rule, Category::Containers, title, "docker", vec![], Size { bytes: reclaim, files: 0, newest: None }, safety, safety == Safety::Safe, why)
                .keyed(rule)
                .detail(format!("docker {}", args.join(" ")))
                .command(&argv, &format!("docker {}", args.join(" "))),
        );
    }
    found
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!(super::parse_size("17.12GB (100%)"), 17_120_000_000);
        assert_eq!(super::parse_size("0B"), 0);
        assert_eq!(super::parse_size("512kB"), 512_000);
    }

    #[test]
    fn builder_caches_and_kiri_space() {
        let v = r#"[{"Name":"buildx_buildkit_kiri-build0_state","Size":"5.339GB"},{"Name":"buildx_buildkit_ci0_state","Size":"1MB"},{"Name":"app_data","Size":"9GB"}]"#;
        assert_eq!(super::builders(v), vec![("kiri-build".to_string(), 5_339_000_000)]);
        assert!(super::builders("null").is_empty());
        assert_eq!(super::reclaimable("Used in VM  8.9 GB\nTaken on macOS   13.8 GB   4.9 GB reclaimable\n"), 4_900_000_000);
        assert_eq!(super::reclaimable("Taken on macOS   8.5 GB   nothing to reclaim"), 0);
    }
}
