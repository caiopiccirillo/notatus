//! Which model runner each project uses, kept in the user's own settings.
//!
//! A runner is a program the app executes, so it must never come from a
//! project file: a project downloaded or shared by someone else could name
//! any command. The choice lives in a settings file in the user's config
//! folder instead, keyed by project ID, and a project starts with no runner
//! until its user picks one.

use crate::app::user_files;
use notatus_core::ProjectId;
use notatus_infer::ExternalModelSpec;
use std::collections::BTreeMap;
use std::path::PathBuf;

const FILE_NAME: &str = "model-runners.json";

pub(super) struct RunnerSettings {
    /// Where choices are saved; `None` keeps them for this session only.
    path: Option<PathBuf>,
    runners: BTreeMap<ProjectId, ExternalModelSpec>,
}

impl RunnerSettings {
    /// The user's settings, or session-only settings when there is no config
    /// folder.
    pub(super) fn for_user() -> Self {
        Self::at(user_files::path(FILE_NAME))
    }

    /// Settings saved at `path`, reading what is already there. A missing or
    /// unreadable file starts empty.
    pub(super) fn at(path: Option<PathBuf>) -> Self {
        let runners = path.as_deref().map(user_files::load).unwrap_or_default();
        Self { path, runners }
    }

    pub(super) fn get(&self, project: ProjectId) -> Option<&ExternalModelSpec> {
        self.runners.get(&project)
    }

    /// Records `spec` for `project` and saves the settings.
    pub(super) fn set(
        &mut self,
        project: ProjectId,
        spec: ExternalModelSpec,
    ) -> std::io::Result<()> {
        self.runners.insert(project, spec);
        match &self.path {
            Some(path) => user_files::save(path, &self.runners),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(program: &str) -> ExternalModelSpec {
        ExternalModelSpec {
            program: PathBuf::from(program),
            args: Vec::new(),
            env: Default::default(),
        }
    }

    #[test]
    fn choices_are_saved_per_project_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/model-runners.json");
        let (first, second) = (ProjectId::new(), ProjectId::new());

        let mut settings = RunnerSettings::at(Some(path.clone()));
        settings.set(first, spec("/opt/yolo")).unwrap();
        settings.set(second, spec("/opt/sam")).unwrap();

        let reloaded = RunnerSettings::at(Some(path));
        assert_eq!(reloaded.get(first), Some(&spec("/opt/yolo")));
        assert_eq!(reloaded.get(second), Some(&spec("/opt/sam")));
        assert_eq!(reloaded.get(ProjectId::new()), None);
    }
}
