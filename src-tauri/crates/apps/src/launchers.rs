//! Games and Windows installs that a launcher manages: Steam games and CrossOver bottles.
//!
//! A Steam game is uninstalled in Steam (`steam://uninstall/<appid>` opens Steam's own dialog), so
//! Steam's library stays in sync. A CrossOver bottle is a self-contained folder: it goes to the
//! Trash like anything else (Undo works; CrossOver picks it up again when it's put back).

use crate::util::{name_of, s, subdirs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// "steam:<appid>" | "crossover:<bottle>"
    pub id: String,
    /// "steam" | "crossover"
    pub launcher: String,
    /// "Steam" | "CrossOver"
    pub launcher_name: String,
    pub name: String,
    /// The install folder (or the bottle).
    pub path: String,
    /// Allocated bytes.
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<i64>,
    /// "app:<launcher .app>" when the launcher is installed, else a glyph key ("game").
    pub icon: String,
    /// Opening this asks the launcher to uninstall it. None: Disko moves `path` to the Trash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uninstall_url: Option<String>,
    /// Something is running from it right now.
    pub running: bool,
}

/// Steam games and CrossOver bottles, largest first.
pub fn games() -> Vec<Game> {
    let home = disko_core::paths::home();
    let procs = crate::util::process_paths();
    let mut v = steam(&home, &procs);
    v.extend(crossover(&home));
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    v
}

fn app_icon(candidates: &[&str], home: &Path) -> String {
    for c in candidates {
        for base in [PathBuf::from("/Applications"), home.join("Applications")] {
            let p = base.join(c);
            if p.is_dir() {
                return format!("app:{}", s(&p));
            }
        }
    }
    "game".into()
}

// ---------- Steam ----------

/// Steamworks Common Redistributables: not a game, Steam reinstalls it.
const STEAM_SKIP: &[&str] = &["228980"];

/// Every Steam library: the default one plus those in `libraryfolders.vdf`.
fn steam_libraries(home: &Path) -> Vec<PathBuf> {
    let default = home.join("Library/Application Support/Steam");
    let mut libs = vec![default.clone()];
    if let Ok(text) = fs::read_to_string(default.join("steamapps/libraryfolders.vdf")) {
        for (k, v) in vdf_pairs(&text) {
            if k == "path" {
                let p = PathBuf::from(v);
                if !libs.contains(&p) {
                    libs.push(p);
                }
            }
        }
    }
    libs.into_iter().filter(|l| l.join("steamapps").is_dir()).collect()
}

/// `"key"  "value"` pairs of a Valve KeyValues file, flat (nesting ignored), unescaped.
pub fn vdf_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut inside = false;
        let mut esc = false;
        for ch in line.trim().chars() {
            if inside {
                if esc {
                    cur.push(ch);
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    inside = false;
                    parts.push(std::mem::take(&mut cur));
                } else {
                    cur.push(ch);
                }
            } else if ch == '"' {
                inside = true;
            }
        }
        if parts.len() == 2 {
            out.push((parts[0].to_ascii_lowercase(), parts[1].clone()));
        }
    }
    out
}

fn steam(home: &Path, procs: &[String]) -> Vec<Game> {
    let icon = app_icon(&["Steam.app"], home);
    let mut out = Vec::new();
    for lib in steam_libraries(home) {
        let apps = lib.join("steamapps");
        let Ok(rd) = fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = fs::read_to_string(e.path()) else { continue };
            let kv = vdf_pairs(&text);
            let get = |k: &str| kv.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
            let (Some(appid), Some(dir)) = (get("appid"), get("installdir")) else { continue };
            if STEAM_SKIP.contains(&appid.as_str()) || dir.is_empty() || dir.contains('/') {
                continue;
            }
            let path = apps.join("common").join(&dir);
            if !path.is_dir() {
                continue;
            }
            let ps = s(&path);
            out.push(Game {
                id: format!("steam:{appid}"),
                launcher: "steam".into(),
                launcher_name: "Steam".into(),
                name: get("name").filter(|n| !n.is_empty()).unwrap_or(dir),
                bytes: crate::size::bytes(&path),
                last_used: get("lastplayed").and_then(|t| t.parse::<i64>().ok()).filter(|t| *t > 0),
                icon: icon.clone(),
                uninstall_url: Some(format!("steam://uninstall/{appid}")),
                running: procs.iter().any(|p| p.starts_with(&format!("{ps}/"))),
                path: ps,
            });
        }
    }
    out
}

// ---------- CrossOver ----------

fn crossover(home: &Path) -> Vec<Game> {
    let icon = app_icon(&["CrossOver.app"], home);
    let mut out = Vec::new();
    for b in subdirs(&home.join("Library/Application Support/CrossOver/Bottles")) {
        // A real bottle has its Windows drive and registry.
        if !b.join("drive_c").is_dir() || !b.join("system.reg").is_file() {
            continue;
        }
        let name = name_of(&b);
        // user.reg is rewritten whenever something runs in the bottle.
        let last = ["user.reg", "system.reg"].iter().filter_map(|f| fs::metadata(b.join(f)).ok()?.modified().ok()).max().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
        out.push(Game {
            id: format!("crossover:{name}"),
            launcher: "crossover".into(),
            launcher_name: "CrossOver".into(),
            bytes: crate::size::bytes(&b),
            last_used: last,
            icon: icon.clone(),
            uninstall_url: None,
            running: false,
            path: s(&b),
            name,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf() {
        let t = "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\"\n\t\"installdir\"\t\t\"Portal 2\"\n\t\"LastPlayed\"\t\t\"1700000000\"\n}\n";
        let kv = vdf_pairs(t);
        assert!(kv.contains(&("appid".into(), "620".into())));
        assert!(kv.contains(&("lastplayed".into(), "1700000000".into())));
        assert_eq!(vdf_pairs("\"path\" \"C:\\\\Games\""), vec![("path".into(), "C:\\Games".into())]);
    }

    #[test]
    fn finds_steam_games_and_bottles() {
        let home = crate::util::test_dir("launchers");
        let apps = home.join("Library/Application Support/Steam/steamapps");
        fs::create_dir_all(apps.join("common/Portal 2")).unwrap();
        fs::write(apps.join("common/Portal 2/game.bin"), vec![1u8; 1 << 20]).unwrap();
        fs::write(apps.join("appmanifest_620.acf"), "\"AppState\"\n{\n\"appid\" \"620\"\n\"name\" \"Portal 2\"\n\"installdir\" \"Portal 2\"\n\"LastPlayed\" \"1700000000\"\n}\n").unwrap();
        // A manifest whose folder is gone, and the redistributables: both skipped.
        fs::write(apps.join("appmanifest_1.acf"), "\"appid\" \"1\"\n\"installdir\" \"Gone\"\n").unwrap();
        fs::create_dir_all(apps.join("common/Steamworks Shared")).unwrap();
        fs::write(apps.join("appmanifest_228980.acf"), "\"appid\" \"228980\"\n\"installdir\" \"Steamworks Shared\"\n").unwrap();
        let g = steam(&home, &[]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Portal 2");
        assert_eq!(g[0].uninstall_url.as_deref(), Some("steam://uninstall/620"));
        assert_eq!(g[0].last_used, Some(1_700_000_000));
        assert!(g[0].bytes >= 1 << 20);

        let bottles = home.join("Library/Application Support/CrossOver/Bottles");
        fs::create_dir_all(bottles.join("Office/drive_c")).unwrap();
        fs::write(bottles.join("Office/system.reg"), "x").unwrap();
        fs::create_dir_all(bottles.join("not-a-bottle")).unwrap();
        let c = crossover(&home);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "Office");
        assert!(c[0].uninstall_url.is_none());
        let _ = fs::remove_dir_all(&home);
    }
}
