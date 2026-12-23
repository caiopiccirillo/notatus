//! Copies of projects that were never saved to a folder.
//!
//! Such a project lives only in memory, so while it is edited a copy goes to
//! the user's config folder. Saving the project somewhere or choosing not to
//! keep it deletes the copy. One that is still there when the app starts comes
//! from a session that ended without either, such as a crash or a power cut,
//! and is offered again.
//!
//! A window holds a lock on its copy, so other windows leave it alone.

use crate::UiState;
use crate::app::helpers::{annotation_count_label, media_count_label};
use crate::app::leaving::Leave;
use crate::app::project_commands::{LoadedProject, load_project};
use crate::app::project_session::ProjectLocation;
use crate::app::user_files;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::Notification;
use gpui_component::{Sizable as _, WindowExt as _};
use notatus_core::{Dataset, ProjectId};
use notatus_storage::{LocalProjectStore, MANIFEST_FILE, StorageError};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

/// The copy of one project that was never saved. Clones share it.
#[derive(Clone)]
pub(super) struct UnsavedCopy(Arc<Mutex<Copy>>);

struct Copy {
    folder: PathBuf,
    /// Locked while a window has the project; `None` once it is deleted.
    lock: Option<File>,
}

impl UnsavedCopy {
    /// Takes the copy called `name` under `root`, whether or not it holds a
    /// project yet. `None` when another window has it.
    fn claim(root: &Path, name: &str) -> std::io::Result<Option<Self>> {
        fs::create_dir_all(root)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(format!("{name}.lock")))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self(Arc::new(Mutex::new(Copy {
                folder: root.join(name),
                lock: Some(lock),
            }))))),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Copy> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn folder(&self) -> PathBuf {
        self.inner().folder.clone()
    }

    fn write(&self, dataset: &Dataset) -> Result<(), StorageError> {
        let copy = self.inner();
        if copy.lock.is_some() {
            LocalProjectStore::new(&copy.folder).save_over(dataset)?;
        }
        Ok(())
    }

    /// Deletes the copy, after a write in progress. Later writes do nothing.
    fn delete(&self) {
        let mut copy = self.inner();
        if copy.lock.take().is_some() {
            let _ = fs::remove_dir_all(&copy.folder);
            let _ = fs::remove_file(copy.folder.with_extension("lock"));
        }
    }
}

/// The unsaved projects this window deals with.
#[derive(Default)]
pub(super) struct UnsavedProjects {
    /// Where the copies are, or `None` to keep none.
    pub(super) root: Option<PathBuf>,
    /// The copy of the open project, once it was edited.
    open: Option<(ProjectId, UnsavedCopy)>,
}

impl UnsavedProjects {
    pub(super) fn for_user() -> Self {
        Self {
            root: user_files::path("unsaved"),
            open: None,
        }
    }

    /// The copy for `project`, taken on first use.
    fn copy_of(&mut self, project: ProjectId) -> std::io::Result<Option<UnsavedCopy>> {
        if let Some((open, copy)) = &self.open
            && *open == project
        {
            return Ok(Some(copy.clone()));
        }
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let copy = UnsavedCopy::claim(root, &project.to_string())?;
        self.open = copy.clone().map(|copy| (project, copy));
        Ok(copy)
    }

    /// Deletes the copy of the open project, which is saved or not wanted.
    pub(super) fn settle(&mut self) {
        if let Some((_, copy)) = self.open.take() {
            copy.delete();
        }
    }
}

/// A project left behind by an earlier session.
struct Leftover {
    copy: UnsavedCopy,
    project: LoadedProject,
}

/// The latest project under `root` that no window has.
fn latest_leftover(root: &Path) -> Option<Leftover> {
    let mut found: Vec<(SystemTime, String)> = fs::read_dir(root)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let manifest = fs::metadata(entry.path().join(MANIFEST_FILE)).ok()?;
            Some((
                manifest.modified().ok()?,
                entry.file_name().into_string().ok()?,
            ))
        })
        .collect();
    found.sort();
    found.into_iter().rev().find_map(|(_, name)| {
        let copy = UnsavedCopy::claim(root, &name).ok()??;
        // One that cannot be read stays where it is.
        let project = load_project(&copy.folder())
            .inspect_err(|error| tracing::warn!(%error, name, "unreadable unsaved project"))
            .ok()?;
        Some(Leftover { copy, project })
    })
}

/// Identifies the offer, so it is made only once at a time.
struct LeftoverNotification;

impl NotatusWindow {
    /// Copies a project without a folder to the user's own files.
    pub(super) fn keep_unsaved_copy(&mut self, cx: &mut Context<Self>) {
        let dataset = self.state.dataset().clone();
        let copy = self.unsaved.copy_of(dataset.manifest.project.id);
        let write = cx.background_executor().spawn(async move {
            match copy.map_err(|error| error.to_string())? {
                Some(copy) => copy.write(&dataset).map_err(|error| error.to_string()),
                None => Ok(()),
            }
        });
        cx.spawn(async move |this, cx| {
            if let Err(error) = write.await {
                let _ = this.update(cx, |this, cx| {
                    // Not a notification: it would come back with each edit.
                    this.status_message =
                        Some(format!("Save this project; no copy could be kept: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Offers the latest project an earlier session left unsaved, if any.
    pub(super) fn offer_leftover_project(&self, cx: &mut Context<Self>) {
        let Some(root) = self.unsaved.root.clone() else {
            return;
        };
        let look = cx
            .background_executor()
            .spawn(async move { latest_leftover(&root) });
        cx.spawn(async move |this, cx| {
            if let Some(leftover) = look.await {
                let _ = this.update(cx, |this, cx| this.show_leftover(leftover, cx));
            }
        })
        .detach();
    }

    fn show_leftover(&mut self, Leftover { copy, project }: Leftover, cx: &mut Context<Self>) {
        let dataset = &project.dataset;
        let message = format!(
            "\u{201c}{}\u{201d}, with {} and {}, was never saved to a folder.",
            dataset.manifest.project.name,
            media_count_label(dataset.assets.len()),
            annotation_count_label(dataset.annotations.len()),
        );
        let view = cx.weak_entity();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(
                    Notification::info(message)
                        .id::<LeftoverNotification>()
                        .title("Unsaved work from last time")
                        .autohide(false)
                        .content(move |_, _, _| answers(view.clone(), copy.clone())),
                    cx,
                );
            });
        });
    }

    /// Opens a project an earlier session left unsaved. It stays unsaved, so
    /// leaving it asks for a folder like before.
    pub(super) fn restore_unsaved(
        &mut self,
        copy: UnsavedCopy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = copy.folder();
        let load = cx
            .background_executor()
            .spawn(async move { load_project(&folder) });
        cx.spawn_in(window, async move |this, cx| {
            let result = load.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if result.is_ok() && this.edited_while_leaving() {
                    return this.leave(Leave::Restore(copy), window, cx);
                }
                let state = result.and_then(|loaded| {
                    UiState::from_dataset(loaded.dataset).map_err(|error| error.to_string())
                });
                match state {
                    Ok(mut state) => {
                        state.mark_never_saved();
                        let project = state.dataset().manifest.project.id;
                        this.replace_project(state, ProjectLocation::Unsaved, cx);
                        this.unsaved.open = Some((project, copy));
                        this.status_message = Some("Restored unsaved project".to_string());
                    }
                    Err(error) => {
                        this.report_failure("Couldn't restore the project", error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn answers(view: gpui::WeakEntity<NotatusWindow>, copy: UnsavedCopy) -> AnyElement {
    let restore_view = view.clone();
    let restored = copy.clone();
    div()
        .flex()
        .gap_2()
        .pt_2()
        .child(
            div().debug_selector(|| "leftover-restore".into()).child(
                Button::new("leftover-restore")
                    .small()
                    .primary()
                    .label("Restore")
                    .on_click(move |_, window, cx| {
                        window.remove_notification::<LeftoverNotification>(cx);
                        let leave = Leave::Restore(restored.clone());
                        let _ =
                            restore_view.update(cx, |notatus, cx| notatus.leave(leave, window, cx));
                    }),
            ),
        )
        .child(
            div().debug_selector(|| "leftover-delete".into()).child(
                Button::new("leftover-delete")
                    .small()
                    .label("Delete it")
                    .on_click(move |_, window, cx| {
                        window.remove_notification::<LeftoverNotification>(cx);
                        copy.delete();
                        // There may be an older one.
                        let _ = view.update(cx, |notatus, cx| notatus.offer_leftover_project(cx));
                    }),
            ),
        )
        .into_any_element()
}
