use crate::paths;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// Set to the public GitHub repo ("owner/name") once it exists; until then the bundled copy is used.
pub const GITHUB_REPO: &str = "Somesh-Thakur/gamer-net-doctor";
const BUNDLED: &str = include_str!("../../lists/process-lists.json");
const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProcessLists {
    pub never_touch: Vec<String>,
    pub anti_cheat: Vec<String>,
    pub suggest_close: Vec<String>,
    pub launchers: Vec<String>,
}

fn parse(text: &str) -> Option<ProcessLists> {
    let mut l: ProcessLists = serde_json::from_str(text).ok()?;
    for v in [&mut l.never_touch, &mut l.anti_cheat, &mut l.suggest_close, &mut l.launchers] {
        v.iter_mut().for_each(|s| *s = s.to_lowercase());
    }
    (!l.never_touch.is_empty()).then_some(l)
}

pub fn bundled() -> ProcessLists { parse(BUNDLED).expect("bundled lists are valid") }

pub fn from_cache_or_bundled(cache: Option<&str>) -> ProcessLists {
    cache.and_then(parse).unwrap_or_else(bundled)
}

/// Where to refresh the lists from. None while the repo is still the placeholder: someone else
/// could own that GitHub account, and these lists decide which apps may be closed.
pub fn remote_url(repo: &str) -> Option<String> {
    (!repo.starts_with("OWNER/")).then(|| format!("https://raw.githubusercontent.com/{repo}/main/lists/process-lists.json"))
}

/// Cached copy if < 24 h old, else fetch from GitHub (5 s), else last cache, else bundled.
pub async fn load() -> ProcessLists {
    let cache = paths::app_dir().join("process-lists.json");
    let fresh = std::fs::metadata(&cache)
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or(MAX_AGE) < MAX_AGE);
    if let (false, Some(url)) = (fresh, remote_url(GITHUB_REPO)) {
        let fetched = async {
            let c = reqwest::Client::builder().timeout(Duration::from_secs(5)).build().ok()?;
            let r = c.get(url).send().await.ok()?.error_for_status().ok()?;
            r.text().await.ok()
        }
        .await;
        if let Some(text) = fetched.filter(|t| parse(t).is_some()) {
            let _ = std::fs::write(&cache, text);
        }
    }
    from_cache_or_bundled(std::fs::read_to_string(&cache).ok().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists_bundled_parses() {
        let l = bundled();
        assert!(l.never_touch.contains(&"csrss.exe".to_string()));
        assert!(l.anti_cheat.contains(&"vgc.exe".to_string()));
    }
    #[test]
    fn lists_bad_cache_falls_back() {
        let l = from_cache_or_bundled(Some("{garbage"));
        assert_eq!(l.never_touch, bundled().never_touch);
    }
    #[test]
    fn placeholder_repo_is_never_fetched() {
        assert_eq!(remote_url("OWNER/gamer-net-doctor"), None);
        assert_eq!(remote_url("someone/gamer-net-doctor").as_deref(), Some("https://raw.githubusercontent.com/someone/gamer-net-doctor/main/lists/process-lists.json"));
    }
    #[test]
    fn lists_are_lowercased() {
        let l = from_cache_or_bundled(Some(r#"{"never_touch":["Foo.EXE"],"anti_cheat":[],"suggest_close":[],"launchers":[]}"#));
        assert_eq!(l.never_touch, vec!["foo.exe"]);
    }
}
