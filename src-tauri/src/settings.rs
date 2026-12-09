use crate::paths;
use serde_json::{Map, Value};

fn file() -> std::path::PathBuf { paths::app_dir().join("settings.json") }

pub fn get(key: &str) -> Option<Value> {
    let text = std::fs::read_to_string(file()).ok()?;
    serde_json::from_str::<Map<String, Value>>(&text).ok()?.remove(key)
}

pub fn set(key: &str, value: Value) -> std::io::Result<()> {
    let mut map = std::fs::read_to_string(file())
        .ok()
        .and_then(|t| serde_json::from_str::<Map<String, Value>>(&t).ok())
        .unwrap_or_default();
    map.insert(key.into(), value);
    let tmp = file().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&map)?)?;
    std::fs::rename(tmp, file())
}
