use crate::app::helpers::plural;
use crate::app::leaving::Leave;
use crate::app::project_session::ProjectLocation;
use crate::app::window::{LeftDock, NotatusWindow, RightDock};
use crate::{AnnotationTool, UiState};
use gpui::{App, Context, PathPromptOptions, SharedString, Window};
use gpui_component::WindowExt as _;
use gpui_component::notification::Notification;
use notatus_core::{AssetId, Dataset, ProjectId};
use notatus_storage::{LocalProjectStore, MANIFEST_FILE, ProjectStamp};
use std::env;
use std::path::{Path, PathBuf};

/// Saves to the project folder through the autosave pipeline, so it never
/// writes at the same time as an autosave. Projects without a folder ask
/// for one first.
pub(super) fn save_project(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let has_folder = view.update(cx, |notatus, cx| {
        if notatus.project_location.path().is_none() {
            return false;
        }
        notatus.save_now(cx);
        true
    });

    if matches!(has_folder, Ok(false)) {
        save_project_as(view, window, cx);
    }
}

pub(super) fn save_project_as(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    save_project_then(view, None, window, cx);
}

/// Asks for a folder and saves the project there, then goes on to `leave`.
/// Cancelling the picker or a failed save stays in the project.
pub(super) fn save_project_then(
    view: gpui::WeakEntity<NotatusWindow>,
    leave: Option<Leave>,
    window: &mut Window,
    cx: &mut App,
) {
    let Ok(project) = view.read_with(cx, |notatus, _| {
        notatus.state.dataset().manifest.project.clone()
    }) else {
        return;
    };
    let suggested_name = suggested_project_folder(&project.name);
    let directory = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let path = cx.prompt_for_new_path(&directory, Some(&suggested_name));

    window
        .spawn(cx, async move |window| match path.await {
            Ok(Ok(Some(path))) => {
                save_current_project_to_path(view, project.id, path, leave, window).await
            }
            Ok(Ok(None)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some("Save cancelled".to_string());
                    cx.notify();
                });
            }
            Ok(Err(error)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some(format!("Save picker failed: {error}"));
                    cx.notify();
                });
            }
            Err(_) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some("Save picker closed unexpectedly".to_string());
                    cx.notify();
                });
            }
        })
        .detach();
}

pub(super) fn prompt_for_new_project(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = view.update(cx, |notatus, cx| {
        notatus.status_message = Some("Choose a folder for the new project".to_string());
        cx.notify();
    });

    let directory = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let path = cx.prompt_for_new_path(&directory, Some("notatus-project"));

    window
        .spawn(cx, async move |window| match path.await {
            Ok(Ok(Some(path))) => {
                let result = initialize_project_at(&path);
                apply_project_load_result(
                    view,
                    result,
                    path,
                    "Created project".to_string(),
                    "Couldn't create the project",
                    window,
                );
            }
            Ok(Ok(None)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some("New project cancelled".to_string());
                    cx.notify();
                });
            }
            Ok(Err(error)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some(format!("New project picker failed: {error}"));
                    cx.notify();
                });
            }
            Err(_) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message =
                        Some("New project picker closed unexpectedly".to_string());
                    cx.notify();
                });
            }
        })
        .detach();
}

pub(super) fn prompt_for_open_project(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = view.update(cx, |notatus, cx| {
        notatus.status_message = Some("Choose a project folder".to_string());
        cx.notify();
    });

    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(SharedString::from("Open project")),
    });

    window
        .spawn(cx, async move |window| match paths.await {
            Ok(Ok(Some(paths))) => {
                let Some(path) = paths.into_iter().next() else {
                    return;
                };
                open_project_at(view, path, window).await;
            }
            Ok(Ok(None)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some("Open project cancelled".to_string());
                    cx.notify();
                });
            }
            Ok(Err(error)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some(format!("Open project picker failed: {error}"));
                    cx.notify();
                });
            }
            Err(_) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message =
                        Some("Open project picker closed unexpectedly".to_string());
                    cx.notify();
                });
            }
        })
        .detach();
}

/// Opens the project in `folder`, forgetting it as a recent one when the
/// folder is gone.
pub(super) fn open_recent_project(
    view: gpui::WeakEntity<NotatusWindow>,
    folder: PathBuf,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |window| {
            let manifest = folder.join(MANIFEST_FILE);
            let missing = window
                .background_executor()
                .spawn(async move { !manifest.exists() })
                .await;
            if !missing {
                return open_project_at(view, folder, window).await;
            }
            let _ = view.update_in(window, |notatus, _, cx| {
                notatus
                    .preferences
                    .update(|preferences| preferences.forget_recent_project(&folder));
                notatus.report_failure(
                    "Couldn't open the project",
                    format!("There is no project in {} any more", folder.display()),
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
}

async fn open_project_at(
    view: gpui::WeakEntity<NotatusWindow>,
    folder: PathBuf,
    window: &mut gpui::AsyncWindowContext,
) {
    let load_path = folder.clone();
    let result = window
        .background_executor()
        .spawn(async move { load_project(&load_path) })
        .await;
    apply_project_load_result(
        view,
        result,
        folder,
        "Opened project".to_string(),
        "Couldn't open the project",
        window,
    );
}

/// Loads the open project again from its folder, after someone else changed
/// the files. Changes not saved yet are copied to the recovery folder first.
pub(super) fn reload_project(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let Ok(Some((folder, mine, asset))) = view.update(cx, |notatus, _| {
        // What is unsaved now is copied to the recovery folder.
        notatus.autosave.may_leave_at = Some(notatus.state.revision());
        let folder = notatus.project_location.path()?.to_path_buf();
        let mine = notatus
            .state
            .is_dirty()
            .then(|| notatus.state.dataset().clone());
        Some((folder, mine, notatus.state.selected_asset()))
    }) else {
        return;
    };
    let path = folder.clone();
    let load = cx.background_executor().spawn(async move {
        let backup = mine
            .map(|dataset| LocalProjectStore::new(&path).back_up_dataset(&dataset))
            .transpose()
            .map_err(|error| error.to_string())?;
        Ok::<_, String>((load_project(&path)?, backup))
    });
    window
        .spawn(cx, async move |window| {
            let (result, message) = match load.await {
                Ok((project, Some(backup))) => (
                    Ok(project),
                    format!(
                        "Loaded the project from disk; your version is in {}",
                        backup.display()
                    ),
                ),
                Ok((project, None)) => (Ok(project), "Loaded the project from disk".to_string()),
                Err(error) => (Err(error), String::new()),
            };
            apply_project_load_result(
                view.clone(),
                result,
                folder,
                message,
                "Couldn't load the project",
                window,
            );
            let _ = view.update(window, |notatus, cx| {
                notatus.return_to_media(asset, cx);
            });
        })
        .detach();
}

/// A project read from disk.
pub(super) struct LoadedProject {
    pub(super) dataset: Dataset,
    stamp: ProjectStamp,
    /// What to tell the person when some of it could not be used.
    notice: Option<String>,
}

pub(super) fn load_project(folder: &Path) -> Result<LoadedProject, String> {
    let (dataset, report) = LocalProjectStore::new(folder)
        .load_dataset_with_report()
        .map_err(|error| error.to_string())?;
    Ok(LoadedProject {
        dataset,
        notice: load_report_notice(&report),
        stamp: report.stamp,
    })
}

fn initialize_project_at(path: &Path) -> Result<LoadedProject, String> {
    if path.join(MANIFEST_FILE).exists() {
        return Err(format!(
            "{} already contains a Notatus project; use Open project",
            path.display()
        ));
    }

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Untitled project");
    let dataset = Dataset::new(name);
    let stamp = LocalProjectStore::new(path)
        .save_over(&dataset)
        .map_err(|error| error.to_string())?;
    Ok(LoadedProject {
        dataset,
        stamp,
        notice: None,
    })
}

/// Saves `project` to `path` and moves the window there, unless another
/// project has taken its place meanwhile.
async fn save_current_project_to_path(
    view: gpui::WeakEntity<NotatusWindow>,
    project: ProjectId,
    path: PathBuf,
    leave: Option<Leave>,
    window: &mut gpui::AsyncWindowContext,
) {
    let Ok(Some((dataset, revision, generation, conflict))) =
        view.update_in(window, |notatus, _, cx| {
            if notatus.state.dataset().manifest.project.id != project {
                notatus.status_message =
                    Some("Nothing saved there: another project is open now".to_string());
                cx.notify();
                return None;
            }
            Some((
                notatus.state.dataset().clone(),
                notatus.state.revision(),
                notatus.autosave.generation(),
                save_as_conflict(&path, notatus.project_location.path()),
            ))
        })
    else {
        return;
    };
    if let Some(conflict) = conflict {
        let _ = view.update_in(window, |notatus, _, cx| {
            notatus.report_failure("Save failed", conflict.to_string(), cx);
        });
        return;
    }
    let save_path = path.clone();
    let result = window
        .background_executor()
        .spawn(async move { LocalProjectStore::new(&save_path).save_over(&dataset) })
        .await
        .map_err(|error| error.to_string());

    let _ = view.update_in(window, |notatus, window, cx| {
        match result {
            Ok(_) if notatus.autosave.generation() != generation => {
                notatus.remember_project(&path);
                notatus.status_message = Some(format!("Saved a copy in {}", path.display()));
            }
            Ok(stamp) => {
                // A save still running for the old folder must not mark
                // anything saved in the new one.
                notatus.settle_disk_changes(cx);
                notatus.autosave.reset();
                notatus.autosave.stamp = Some(stamp);
                notatus.state.mark_revision_saved(revision);
                notatus.unsaved.settle();
                notatus.remember_project(&path);
                notatus.project_location = ProjectLocation::local(path);
                notatus.status_message = Some("Saved project".to_string());
                if let Some(leave) = leave {
                    notatus.leave(leave, window, cx);
                }
            }
            Err(error) => notatus.report_failure("Save failed", error, cx),
        }
        cx.notify();
    });
}

fn apply_project_load_result(
    view: gpui::WeakEntity<NotatusWindow>,
    result: Result<LoadedProject, String>,
    folder: PathBuf,
    success_message: String,
    failure_title: &'static str,
    window: &mut gpui::AsyncWindowContext,
) {
    let _ = view.update_in(window, |notatus, window, cx| {
        if result.is_ok() && notatus.edited_while_leaving() {
            return notatus.load_again(folder, window, cx);
        }
        let result = result.and_then(|loaded| {
            let state = UiState::from_dataset(loaded.dataset).map_err(|error| error.to_string())?;
            Ok((state, loaded.stamp, loaded.notice))
        });
        match result {
            Ok((state, stamp, notice)) => {
                notatus.replace_project(state, ProjectLocation::local(&folder), cx);
                notatus.autosave.stamp = Some(stamp);
                notatus.remember_project(&folder);
                notatus.status_message = Some(match &notice {
                    Some(notice) => format!("{success_message}; {notice}"),
                    None => success_message,
                });
                if let Some(notice) = notice {
                    window.push_notification(
                        Notification::warning(notice)
                            .title("Some records were set aside")
                            .autohide(false),
                        cx,
                    );
                }
            }
            Err(error) => notatus.report_failure(failure_title, error, cx),
        }
        cx.notify();
    });
}

impl NotatusWindow {
    /// Shows `state`, found at `location`, in place of the open project.
    pub(super) fn replace_project(
        &mut self,
        mut state: UiState,
        location: ProjectLocation,
        cx: &mut Context<Self>,
    ) {
        state.set_tool(AnnotationTool::DrawBox);
        let project = state.dataset().manifest.project.id;
        if self.state.dataset().manifest.project.id != project {
            // Its results have nowhere to go.
            self.model_run = Default::default();
        }
        self.unsaved.settle();
        self.state = state;
        self.settle_disk_changes(cx);
        self.autosave.reset();
        self.project_location = location;
        self.left_dock = LeftDock::Media;
        self.right_dock = RightDock::Annotations;
        self.tools.change_media();
        self.move_polygon_tool();
        self.canvas_image_layout.borrow_mut().take();
    }

    /// Starts over with opening `folder`, because this project was edited
    /// while the other one loaded. What was edited is kept first.
    fn load_again(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Its suggestions are edits too, and would come between every time.
        self.model_run = Default::default();
        if self.autosave.changed_on_disk && self.project_location.path() == Some(&folder) {
            let view = cx.weak_entity();
            window.defer(cx, move |window, cx| reload_project(view, window, cx));
        } else {
            self.leave(Leave::OpenRecent(folder), window, cx);
        }
    }

    /// Shows `asset` again after a reload, if the project still has it.
    fn return_to_media(&mut self, asset: Option<AssetId>, cx: &mut Context<Self>) {
        if let Some(asset) = asset.filter(|id| self.state.dataset().asset_by_id(*id).is_some()) {
            let message = self.status_message.take();
            self.go_to_media(asset, cx);
            self.status_message = message;
        }
    }

    fn remember_project(&mut self, folder: &Path) {
        self.preferences
            .update(|preferences| preferences.add_recent_project(folder));
    }

    /// Projects to offer opening again, newest first, without the open one.
    pub(super) fn recent_projects(&self) -> Vec<PathBuf> {
        self.preferences
            .get()
            .recent_projects
            .iter()
            .filter(|folder| Some(folder.as_path()) != self.project_location.path())
            .cloned()
            .collect()
    }
}

/// Why saving the project to `target` would destroy another project, if it
/// would: the folder already holds a different Notatus project.
fn save_as_conflict(target: &Path, current: Option<&Path>) -> Option<String> {
    if !target.join(MANIFEST_FILE).exists() {
        return None;
    }
    let same_folder = current.is_some_and(|current| {
        current == target
            || current
                .canonicalize()
                .ok()
                .zip(target.canonicalize().ok())
                .is_some_and(|(current, target)| current == target)
    });
    (!same_folder).then(|| {
        format!(
            "{} already contains another Notatus project; open it or choose an empty folder",
            target.display()
        )
    })
}

/// What to tell someone when opening their project skipped records.
fn load_report_notice(report: &notatus_storage::LoadReport) -> Option<String> {
    const SHOWN: usize = 3;
    if report.is_clean() {
        return None;
    }
    let count = report.issues.len();
    let mut notice = format!(
        "{count} record{} could not be used and {} left out",
        plural(count),
        if count == 1 { "was" } else { "were" }
    );
    if let Some(dir) = &report.recovery_dir {
        notice.push_str(&format!(
            ". The original files were copied to {}",
            dir.display()
        ));
    }
    notice.push(':');
    for issue in report.issues.iter().take(SHOWN) {
        notice.push_str(&format!("\n• {issue}"));
    }
    if count > SHOWN {
        notice.push_str(&format!("\n• …and {} more", count - SHOWN));
    }
    Some(notice)
}

fn suggested_project_folder(name: &str) -> String {
    let suggested: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let suggested = suggested.trim_matches('-');
    if suggested.is_empty() {
        "notatus-project".to_string()
    } else {
        suggested.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_as_refuses_to_overwrite_another_project() {
        let other = tempfile::tempdir().unwrap();
        LocalProjectStore::new(other.path())
            .initialize("other")
            .unwrap();
        let empty = tempfile::tempdir().unwrap();

        assert!(save_as_conflict(other.path(), None).is_some());
        assert!(save_as_conflict(other.path(), Some(empty.path())).is_some());
        assert_eq!(save_as_conflict(other.path(), Some(other.path())), None);
        assert_eq!(save_as_conflict(empty.path(), None), None);
    }

    #[test]
    fn load_notice_summarizes_skipped_records() {
        let clean = notatus_storage::LoadReport::default();
        assert_eq!(load_report_notice(&clean), None);

        let issue = |message: &str| notatus_storage::LoadIssue {
            file: notatus_storage::ANNOTATIONS_FILE,
            line: None,
            message: message.to_string(),
        };
        let report = notatus_storage::LoadReport {
            issues: (1..=5).map(|n| issue(&format!("problem {n}"))).collect(),
            recovery_dir: Some(PathBuf::from("/p/.notatus-recovery/x")),
            ..Default::default()
        };
        let notice = load_report_notice(&report).unwrap();

        assert!(notice.starts_with("5 records could not be used and were left out"));
        assert!(notice.contains("/p/.notatus-recovery/x"));
        assert!(notice.contains("annotations.jsonl: problem 3"));
        assert!(!notice.contains("problem 4"));
        assert!(notice.ends_with("…and 2 more"));
    }

    #[test]
    fn suggested_project_folder_normalizes_name() {
        assert_eq!(suggested_project_folder("Road Signs 01"), "road-signs-01");
        assert_eq!(suggested_project_folder("   "), "notatus-project");
    }
}
