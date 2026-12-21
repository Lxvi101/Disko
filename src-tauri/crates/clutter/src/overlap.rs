//! Findings that describe the same space twice. A community or learned rule can match a folder a
//! built-in rule already reports (`~/Library/Caches/CocoaPods`), and one finding can sit inside
//! another. Only one of them is shown, so totals never count the same bytes twice.

use disko_core::{Finding, Safety, Source};
use std::collections::{BTreeMap, HashSet};

fn inside(p: &str, root: &str) -> bool {
    p == root || p.strip_prefix(root.trim_end_matches('/')).is_some_and(|rest| rest.starts_with('/'))
}

/// Every path of `f` is one of `g`'s paths or inside one.
pub fn covers(g: &Finding, f: &Finding) -> bool {
    !g.paths.is_empty() && !f.paths.is_empty() && f.paths.iter().all(|p| g.paths.iter().any(|q| inside(p, q)))
}

/// Disko's own rules first, then the user's, then agents' and the community's.
fn source(f: &Finding) -> u8 {
    match f.source {
        Source::Builtin if !f.rule.starts_with("community.") && !f.rule.starts_with("learned.") => 0,
        Source::User | Source::Builtin => 1,
        Source::Agent | Source::Community => 2,
    }
}

fn rank(f: &Finding) -> (u8, u8, std::cmp::Reverse<u64>) {
    (source(f), if f.safety == Safety::Safe { 0 } else { 1 }, std::cmp::Reverse(f.bytes))
}

/// `g` takes `f`'s place: it covers all of `f`, and either covers more, or covers the same and
/// ranks higher (by [`source`]; Safe before Review; bigger first; then by id, so the choice never
/// flips). A finding in use doesn't hide one that isn't, unless it comes from a better source:
/// Disko's own rule knows a folder is in use (`npm is running`) where a community glob can't.
pub fn shadows(g: &Finding, f: &Finding) -> bool {
    if g.id == f.id || !covers(g, f) {
        return false;
    }
    if g.busy.is_some() && f.busy.is_none() && source(g) >= source(f) {
        return false;
    }
    if !covers(f, g) {
        return true;
    }
    (rank(g), &g.id) < (rank(f), &f.id)
}

/// Bring `hidden` (ids shadowed by another finding) up to date after the findings in `touched`
/// were added, changed or removed in `map`. Returns the *other* findings that just became hidden
/// and those that became visible again; whether a touched one is visible is `!hidden.contains`.
pub fn reshadow(map: &BTreeMap<String, Finding>, hidden: &mut HashSet<String>, touched: &[String]) -> (Vec<String>, Vec<String>) {
    let mut hide = Vec::new();
    let mut show = Vec::new();
    let touched_set: HashSet<&str> = touched.iter().map(String::as_str).collect();
    for id in touched {
        let Some(f) = map.get(id) else {
            hidden.remove(id);
            continue;
        };
        if map.values().any(|g| shadows(g, f)) {
            hidden.insert(id.clone());
        } else {
            hidden.remove(id);
        }
        for g in map.values() {
            if !touched_set.contains(g.id.as_str()) && shadows(f, g) && hidden.insert(g.id.clone()) {
                hide.push(g.id.clone());
            }
        }
    }
    // Hidden ones whose cover went away or shrank come back.
    let rest: Vec<String> = hidden.iter().filter(|id| !touched_set.contains(id.as_str())).cloned().collect();
    for id in rest {
        match map.get(&id) {
            None => {
                hidden.remove(&id);
            }
            Some(f) if !map.values().any(|g| shadows(g, f)) => {
                hidden.remove(&id);
                hide.retain(|h| h != &id);
                show.push(id);
            }
            Some(_) => {}
        }
    }
    (hide, show)
}

#[cfg(test)]
mod tests {
    use super::*;
    use disko_core::{Action, Category};

    fn f(id: &str, rule: &str, source: Source, paths: &[&str], bytes: u64) -> Finding {
        Finding {
            id: id.into(),
            rule: rule.into(),
            category: Category::Packages,
            title: id.into(),
            detail: None,
            icon: "box".into(),
            paths: paths.iter().map(|s| s.to_string()).collect(),
            bytes,
            shared: 0,
            last_used: None,
            safety: if source == Source::Builtin { Safety::Safe } else { Safety::Review },
            action: Action::Delete,
            regrows: true,
            why: String::new(),
            busy: None,
            admin: false,
            source,
        }
    }

    #[test]
    fn same_folder_from_a_community_rule_is_hidden() {
        let builtin = f("packages.cocoapods:1", "packages.cocoapods", Source::Builtin, &["/u/Library/Caches/CocoaPods"], 901);
        let community = f("community.cocoapods-cache:2", "community.cocoapods-cache", Source::Community, &["/u/Library/Caches/CocoaPods"], 897);
        assert!(shadows(&builtin, &community));
        assert!(!shadows(&community, &builtin));
    }

    #[test]
    fn a_finding_covering_more_wins() {
        let bun = f("packages.bun:1", "packages.bun", Source::Builtin, &["/u/.bun/install/cache", "/u/Library/Caches/bun"], 47);
        let cache = f("community.bun:2", "community.bun", Source::Community, &["/u/.bun/install/cache"], 31);
        assert!(shadows(&bun, &cache));
        assert!(!shadows(&cache, &bun));
        // Nested: the parent wins, whoever made it.
        let parent = f("learned.x:3", "learned.x", Source::User, &["/u/.bun"], 60);
        assert!(shadows(&parent, &cache));
        assert!(!shadows(&cache, &parent));
    }

    #[test]
    fn similar_names_and_disjoint_paths_dont_overlap() {
        let a = f("a", "packages.a", Source::Builtin, &["/u/.npm"], 1);
        let b = f("b", "community.b", Source::Community, &["/u/.npmrc-cache"], 1);
        assert!(!shadows(&a, &b) && !shadows(&b, &a));
        let none = f("c", "extras.simulator-runtime", Source::Builtin, &[], 1);
        assert!(!shadows(&a, &none) && !shadows(&none, &a));
    }

    #[test]
    fn in_use_knowledge_of_builtin_rules_wins() {
        // Disko knows npm is running; the community glob doesn't, so it mustn't look removable.
        let mut builtin = f("packages.npm:1", "packages.npm", Source::Builtin, &["/u/.npm/_cacache"], 2);
        let community = f("community.npm:2", "community.npm", Source::Community, &["/u/.npm/_cacache"], 2);
        builtin.busy = Some("npm is running".into());
        assert!(shadows(&builtin, &community));
        assert!(!shadows(&community, &builtin));
    }

    #[test]
    fn a_busy_parent_doesnt_hide_a_removable_child_of_the_same_source() {
        let mut worktree = f("agents.worktree:1", "agents.worktree", Source::Builtin, &["/u/wt"], 10);
        let target = f("build.rust:2", "build.rust", Source::Builtin, &["/u/wt/target"], 8);
        worktree.busy = Some("codex is using it".into());
        assert!(!shadows(&worktree, &target));
        worktree.busy = None;
        assert!(shadows(&worktree, &target));
    }

    #[test]
    fn identical_twins_pick_one() {
        let a = f("x:1", "packages.x", Source::Builtin, &["/u/a"], 5);
        let b = f("x:2", "packages.y", Source::Builtin, &["/u/a"], 5);
        assert!(shadows(&a, &b) != shadows(&b, &a));
    }

    #[test]
    fn reshadow_hides_and_brings_back() {
        let builtin = f("packages.npm:1", "packages.npm", Source::Builtin, &["/u/.npm/_cacache"], 2);
        let community = f("community.npm:2", "community.npm", Source::Community, &["/u/.npm/_cacache"], 2);
        let mut map = BTreeMap::new();
        let mut hidden = HashSet::new();
        // The community one arrives first and is shown.
        map.insert(community.id.clone(), community.clone());
        let (h, s) = reshadow(&map, &mut hidden, &[community.id.clone()]);
        assert!(h.is_empty() && s.is_empty() && hidden.is_empty());
        // The built-in one arrives: the community one is hidden.
        map.insert(builtin.id.clone(), builtin.clone());
        let (h, s) = reshadow(&map, &mut hidden, &[builtin.id.clone()]);
        assert_eq!(h, vec![community.id.clone()]);
        assert!(s.is_empty() && !hidden.contains(&builtin.id));
        // The built-in one goes: the community one comes back.
        map.remove(&builtin.id);
        let (h, s) = reshadow(&map, &mut hidden, &[builtin.id.clone()]);
        assert!(h.is_empty());
        assert_eq!(s, vec![community.id.clone()]);
        assert!(hidden.is_empty());
    }
}
