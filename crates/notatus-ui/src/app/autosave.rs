//! Saving projects that live on disk.
//!
//! Every write to the project folder goes through one pipeline with at most
//! one save in flight, so a manual save can never race an autosave writing
//! the same files. Edits schedule a save a short moment later, Ctrl+S saves
//! right away, and closing the window waits for the last save to land.
//!
//! Saves run on a background thread. A save that finishes after newer edits
//! only marks the revision it wrote as saved.

use crate::app::leaving::Leave;
use crate::app::project_session::ProjectLocation;
use crate::app::window::NotatusWindow;
use gpui::{Context, Window};
use notatus_core::Dataset;
use notatus_storage::{LocalProjectStore, ProjectStamp, StorageError};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct AutosaveState {
    pub(super) enabled: bool,
    /// Pending debounce timer. Replacing it cancels the previous one.
    timer: Option<gpui::Task<()>>,
    saving: bool,
    /// The revision last handed to the scheduler, to ignore re-renders.
    pub(super) scheduled_revision: Option<u64>,
    /// Bumped when another project is loaded, so late saves are ignored.
    generation: u64,
    /// Someone asked to save while a save was running; start another one
    /// as soon as it finishes, since it may predate their latest edit.
    save_requested: bool,
    /// Report "Saved project" when the current save finishes, because
    /// someone asked for it rather than the timer.
    announce: bool,
    /// What waits for pending changes to reach disk.
    leaving: Option<Leave>,
    /// The project files as this window last read or wrote them, or `None`
    /// for a folder it has not written to yet.
    pub(super) stamp: Option<ProjectStamp>,
    /// Someone else changed the project files. Saving is paused until the
    /// person picks a version; see `disk_changes.rs`.
    pub(super) changed_on_disk: bool,
    /// The revision the project may be left at: what is unsaved in it was
    /// given up. Edits made since then still have to be asked about.
    pub(super) may_leave_at: Option<u64>,
    /// Closing may go ahead without saving: everything is saved or the
    /// person chose to discard what is not.
    close_confirmed: bool,
}

/// What a save may replace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Overwrite {
    /// Only what this window last read or wrote.
    Own,
    /// Whatever is there, after copying it to the recovery folder.
    AfterBackup,
}

/// A save that reached the disk.
struct Saved {
    stamp: ProjectStamp,
    /// Where the version it replaced was copied, if that was not ours.
    backup: Option<PathBuf>,
}

fn write_project(
    folder: &Path,
    dataset: &Dataset,
    stamp: Option<&ProjectStamp>,
    overwrite: Overwrite,
) -> Result<Saved, StorageError> {
    let store = LocalProjectStore::new(folder);
    let backup = match overwrite {
        Overwrite::AfterBackup => Some(store.back_up_files()?),
        Overwrite::Own => None,
    };
    let stamp = match (overwrite, stamp) {
        (Overwrite::Own, Some(stamp)) => store.save_if_unchanged(dataset, stamp)?,
        _ => store.save_over(dataset)?,
    };
    Ok(Saved { stamp, backup })
}

impl AutosaveState {
    pub(super) fn new() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    /// Differs once another project, or another version of it, is loaded.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn is_saving(&self) -> bool {
        self.saving
    }

    /// Forgets pending work after the project was replaced or moved.
    pub(super) fn reset(&mut self) {
        let enabled = self.enabled;
        let generation = self.generation + 1;
        *self = Self {
            enabled,
            generation,
            ..Self::default()
        };
    }
}

impl NotatusWindow {
    /// Schedules a save when the dataset changed since the last save.
    /// Call after every update that may have mutated state.
    pub(super) fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.state.is_dirty() {
            // Undone to what is saved. Redoing it comes back to a revision
            // that was scheduled before and is due again.
            self.autosave.scheduled_revision = None;
            return;
        }
        if !self.autosave.enabled
            || self.autosave.changed_on_disk
            || self.autosave.scheduled_revision == Some(self.state.revision())
        {
            return;
        }
        self.autosave.scheduled_revision = Some(self.state.revision());
        self.autosave.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.autosave_now(cx));
        }));
    }

    fn autosave_now(&mut self, cx: &mut Context<Self>) {
        self.autosave.timer = None;
        if self.autosave.saving {
            // The running save reschedules once it finishes.
            return;
        }
        if self.state.is_dirty() && self.project_location.path().is_none() {
            self.keep_unsaved_copy(cx);
        } else if self.state.is_dirty() && !self.autosave.changed_on_disk {
            self.start_save(Overwrite::Own, cx);
        }
    }

    /// Saves to the project folder right away, even when nothing changed,
    /// and reports the result. Waits for a save already running first.
    /// While the files on disk are someone else's, asks about them again.
    pub(super) fn save_now(&mut self, cx: &mut Context<Self>) {
        if self.autosave.changed_on_disk {
            return self.ask_about_disk_changes(cx);
        }
        self.save_with(Overwrite::Own, cx);
    }

    /// Saves right away, replacing no more than `overwrite` allows.
    pub(super) fn save_with(&mut self, overwrite: Overwrite, cx: &mut Context<Self>) {
        if self.project_location.path().is_none() {
            return;
        }
        self.autosave.timer = None;
        self.autosave.announce = true;
        if self.autosave.saving {
            self.autosave.save_requested = true;
        } else {
            self.start_save(overwrite, cx);
        }
        cx.notify();
    }

    fn start_save(&mut self, overwrite: Overwrite, cx: &mut Context<Self>) {
        let Some(path) = self.project_location.path().map(Path::to_path_buf) else {
            return;
        };

        let revision = self.state.revision();
        let generation = self.autosave.generation;
        let dataset = self.state.dataset().clone();
        let stamp = self.autosave.stamp.clone();
        self.autosave.saving = true;
        cx.notify();

        let save = cx
            .background_executor()
            .spawn(async move { write_project(&path, &dataset, stamp.as_ref(), overwrite) });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                if this.autosave.generation == generation {
                    this.finish_save(revision, result, cx);
                }
            });
        })
        .detach();
    }

    fn finish_save(
        &mut self,
        revision: u64,
        result: Result<Saved, StorageError>,
        cx: &mut Context<Self>,
    ) {
        self.autosave.saving = false;
        let saved = match result {
            Ok(saved) => saved,
            Err(error) => return self.finish_failed_save(error, cx),
        };

        self.autosave.stamp = Some(saved.stamp);
        self.settle_disk_changes(cx);
        self.state.mark_revision_saved(revision);
        self.autosave.scheduled_revision = None;
        if std::mem::take(&mut self.autosave.save_requested) {
            self.start_save(Overwrite::Own, cx);
        } else if let Some(leave) = self.autosave.leaving.take() {
            if self.state.is_dirty() {
                self.autosave.leaving = Some(leave);
                self.start_save(Overwrite::Own, cx);
            } else {
                self.status_message = None;
                self.go_on_to(leave, cx);
            }
        } else {
            if std::mem::take(&mut self.autosave.announce) {
                self.status_message = Some(match saved.backup {
                    Some(dir) => {
                        format!("Saved project; the other version is in {}", dir.display())
                    }
                    None => "Saved project".to_string(),
                });
            }
            self.schedule_autosave(cx);
        }
        cx.notify();
    }

    fn finish_failed_save(&mut self, error: StorageError, cx: &mut Context<Self>) {
        let announced = std::mem::take(&mut self.autosave.announce);
        self.autosave.save_requested = false;
        let changed_on_disk = matches!(error, StorageError::ChangedOnDisk { .. });
        if changed_on_disk {
            self.ask_about_disk_changes(cx);
        }
        let error = error.to_string();
        let title = if announced {
            "Save failed"
        } else {
            "Autosave failed"
        };
        if let Some(leave) = self.autosave.leaving.take() {
            // The dialog says so already.
            self.status_message = Some(format!("{title}: {error}"));
            self.confirm_leave_after_failed_save(leave, error, cx);
        } else if !changed_on_disk {
            self.report_failure(title, error, cx);
        }
        // Retry only after the next edit, not in a loop.
        cx.notify();
    }

    /// Whether leaving the project now would lose changes or cut off a save.
    pub(super) fn has_pending_work(&self) -> bool {
        self.state.is_dirty() || self.autosave.saving
    }

    /// Whether something was edited since it was settled that the project may
    /// be left, as opening another one takes a moment.
    pub(super) fn edited_while_leaving(&self) -> bool {
        self.has_pending_work() && self.autosave.may_leave_at != Some(self.state.revision())
    }

    /// Saves pending changes, then goes on to `leave`.
    pub(super) fn save_then_leave(&mut self, leave: Leave, cx: &mut Context<Self>) {
        self.autosave.leaving = Some(leave);
        self.autosave.timer = None;
        if !self.autosave.saving {
            self.start_save(Overwrite::Own, cx);
        }
    }

    /// Decides whether the window may close right now. When it may not,
    /// [`Self::leave`] closes it once that is safe.
    pub(super) fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.autosave.close_confirmed || !(self.has_pending_work() || self.is_exporting()) {
            self.unsaved.settle();
            return true;
        }
        self.leave(Leave::Close, window, cx);
        false
    }

    pub(super) fn close_window(&mut self, cx: &mut Context<Self>) {
        self.autosave.close_confirmed = true;
        self.unsaved.settle();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
    }

    /// Short save-state text for the status bar.
    pub(super) fn save_status(&self) -> &'static str {
        if self.autosave.saving {
            return "Saving…";
        }
        if self.autosave.changed_on_disk {
            return "Changed on disk";
        }
        match (&self.project_location, self.state.is_dirty()) {
            (ProjectLocation::Unsaved, _) => "Not saved to disk",
            (_, false) => "Saved",
            (ProjectLocation::Local(_), true) if self.autosave.enabled => "Edited",
            (ProjectLocation::Local(_), true) => "Unsaved",
        }
    }
}
