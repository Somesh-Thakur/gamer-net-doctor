use std::path::{Path, PathBuf};

/// Value of every `"key"  "value"` line with the given key (Valve KeyValues, unescaped).
fn kv_values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    let k = format!("\"{key}\"");
    text.lines().filter_map(move |l| {
        let l = l.trim().trim_start_matches('\u{feff}');
        let rest = l.strip_prefix(&k)?.trim();
        Some(rest.strip_prefix('"')?.strip_suffix('"')?.replace("\\\\", "\\"))
    })
}

pub fn steam_library_paths(vdf: &str) -> Vec<PathBuf> {
    kv_values(vdf, "path").map(PathBuf::from).collect()
}

pub fn steam_installdir(acf: &str) -> Option<String> {
    kv_values(acf, "installdir").next()
}

pub fn epic_install_location(item_json: &str) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(item_json.trim_start_matches('\u{feff}')).ok()?;
    Some(PathBuf::from(v.get("InstallLocation")?.as_str()?))
}

fn steam_root() -> Option<PathBuf> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut buf = [0u16; 520];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Valve\\Steam"), w!("SteamPath"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut size))
    };
    if rc.is_err() { return None; }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Install folders of every Steam and Epic game. Missing launchers → empty, never an error.
/// Games from launchers whose library folders we do not parse (Riot, Xbox, EA, Ubisoft, GOG, Battle.net).
pub fn in_launcher_games_folder(exe: &Path) -> bool {
    let p = exe.to_string_lossy().to_ascii_lowercase();
    let launcher_app = p.contains(r"\riot games\riot client\");
    !launcher_app && [r"\riot games\", r"\xboxgames\", r"\ea games\", r"\ubisoft game launcher\games\", r"\gog galaxy\games\", r"\battle.net\games\"]
        .iter().any(|s| p.contains(s))
}

pub fn game_dirs() -> Vec<PathBuf> {
    let epic = std::env::var_os("PROGRAMDATA").map(PathBuf::from).unwrap_or_default().join(r"Epic\EpicGamesLauncher\Data\Manifests");
    game_dirs_from(steam_root(), &epic)
}

pub fn game_dirs_from(steam_root: Option<PathBuf>, epic_manifests: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(root) = steam_root {
        let vdf = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
        let mut libs = steam_library_paths(&vdf);
        if libs.is_empty() { libs.push(root); }
        for lib in libs {
            let apps = lib.join("steamapps");
            for e in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    if let Some(dir) = std::fs::read_to_string(e.path()).ok().as_deref().and_then(steam_installdir) {
                        out.push(apps.join("common").join(dir));
                    }
                }
            }
        }
    }
    for e in std::fs::read_dir(epic_manifests).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "item") {
            if let Some(p) = std::fs::read_to_string(e.path()).ok().as_deref().and_then(epic_install_location) {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vdf_two_libraries() {
        let p = steam_library_paths(include_str!("../tests/fixtures/libraryfolders.vdf"));
        assert_eq!(p, vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]);
    }
    #[test]
    fn acf_installdir() {
        assert_eq!(steam_installdir(include_str!("../tests/fixtures/appmanifest_730.acf")).as_deref(), Some("Counter-Strike Global Offensive"));
    }
    #[test]
    fn epic_location() {
        assert_eq!(epic_install_location(include_str!("../tests/fixtures/epic.item")), Some(PathBuf::from(r"E:\Epic Games\Fortnite")));
    }
    #[test]
    fn game_dirs_missing_steam_is_empty() {
        assert!(game_dirs_from(None, Path::new(r"Z:\does\not\exist")).is_empty());
    }
}

#[cfg(test)]
mod launcher_path_tests {
    use super::*;
    #[test]
    fn games_from_other_launchers_count_as_games() {
        for p in [r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe",
                  r"D:\XboxGames\Forza\Content\forza.exe", r"C:\Program Files\EA Games\FC 25\FC25.exe",
                  r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Rainbow Six\R6.exe",
                  r"C:\Program Files (x86)\GOG Galaxy\Games\Witcher\witcher3.exe"] {
            assert!(in_launcher_games_folder(Path::new(p)), "{p}");
        }
        for p in [r"C:\Riot Games\Riot Client\RiotClientServices.exe",
                  r"C:\Users\me\AppData\Local\AnthropicClaude\app-1.0\claude.exe"] {
            assert!(!in_launcher_games_folder(Path::new(p)), "{p}");
        }
    }
}
