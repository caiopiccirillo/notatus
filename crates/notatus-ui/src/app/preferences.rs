//! How someone likes the app, kept in their own settings and never in a
//! project, so opening someone else's project changes nothing here.

use crate::app::user_files;
use crate::app::view_options::CanvasViewOptions;
use gpui_component::ThemeMode;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const FILE_NAME: &str = "preferences.json";

/// Settings missing from the file, such as ones added later, take their
/// defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    /// The theme chosen over the system's, if one was.
    pub(super) theme: Option<ThemeMode>,
    pub(super) view: CanvasViewOptions,
}

impl Preferences {
    /// Switches to `mode`. Choosing what the system already uses goes back
    /// to following it.
    pub(super) fn choose_theme(&mut self, mode: ThemeMode, system: ThemeMode) {
        self.theme = (mode != system).then_some(mode);
    }
}

pub(super) struct UserPreferences {
    /// Where they are saved; `None` keeps them for this session only.
    path: Option<PathBuf>,
    current: Preferences,
}

impl UserPreferences {
    pub(super) fn for_user() -> Self {
        Self::at(user_files::path(FILE_NAME))
    }

    /// Preferences saved at `path`, reading what is already there.
    pub(super) fn at(path: Option<PathBuf>) -> Self {
        let current = path.as_deref().map(user_files::load).unwrap_or_default();
        Self { path, current }
    }

    pub(super) fn get(&self) -> &Preferences {
        &self.current
    }

    /// Changes the preferences and saves them. The file is read again first,
    /// to keep what another window of the app saved since. A failed save only
    /// costs remembering the change, so it is logged rather than shown.
    pub(super) fn update(&mut self, change: impl FnOnce(&mut Preferences)) {
        if let Some(path) = &self.path {
            if path.exists() {
                self.current = user_files::load(path);
            }
            change(&mut self.current);
            if let Err(error) = user_files::save(path, &self.current) {
                tracing::warn!(%error, "could not save preferences");
            }
        } else {
            change(&mut self.current);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_keep_what_another_window_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let mut first = UserPreferences::at(Some(path.clone()));
        let mut second = UserPreferences::at(Some(path.clone()));

        first.update(|preferences| preferences.theme = Some(ThemeMode::Dark));
        second.update(|_| {});

        assert_eq!(second.get().theme, Some(ThemeMode::Dark));
        assert_eq!(
            UserPreferences::at(Some(path)).get().theme,
            Some(ThemeMode::Dark)
        );
    }

    #[test]
    fn choosing_the_system_theme_follows_the_system() {
        let mut preferences = Preferences::default();
        preferences.choose_theme(ThemeMode::Dark, ThemeMode::Light);
        assert_eq!(preferences.theme, Some(ThemeMode::Dark));
        preferences.choose_theme(ThemeMode::Light, ThemeMode::Light);
        assert_eq!(preferences.theme, None);
    }
}
