//! Small JSON files in the user's config folder, for what belongs to the
//! person rather than to a project.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// Where the settings file `name` lives, or `None` when the platform names no
/// config folder. Tests get `None` too, so they never touch the real one.
pub(super) fn path(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    config_dir().map(|dir| dir.join("notatus").join(name))
}

/// Reads settings. A missing or unreadable file gives the defaults.
pub(super) fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes settings through a temporary file, so a crash cannot leave them
/// half written.
pub(super) fn save<T: Serialize>(path: &Path, settings: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json)?;
    std::fs::rename(&temp, path)
}

/// The platform's folder for per-user settings.
fn config_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if cfg!(target_os = "windows") {
        env("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert!(load::<Vec<u32>>(&path).is_empty());

        std::fs::write(&path, "not json").unwrap();
        assert!(load::<Vec<u32>>(&path).is_empty());
    }

    #[test]
    fn tests_never_use_the_real_settings() {
        assert_eq!(path("anything.json"), None);
    }
}
