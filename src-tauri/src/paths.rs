use std::path::PathBuf;

/// Placeholder app name; change here only.
pub const APP_DIR: &str = "GamerNetDoctor";

/// `%APPDATA%\GamerNetDoctor`, created if missing.
pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(APP_DIR);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_dir_ends_with_app_name() {
        assert!(app_dir().ends_with("GamerNetDoctor"));
    }
}
