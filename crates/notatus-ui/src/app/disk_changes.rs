//! Project files that changed on disk while the project is open.
//!
//! `git pull`, `dvc checkout`, a script, or a second window may write to an
//! open project. Saving then would undo what they brought in, so saving
//! stops and the person picks a version. Whichever they pick, the other one is
//! first copied into the project's recovery folder.

use crate::app::autosave::Overwrite;
use crate::app::project_commands::reload_project;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Window, div};
use gpui_component::button::Button;
use gpui_component::notification::Notification;
use gpui_component::{Sizable as _, WindowExt as _};
use notatus_storage::LocalProjectStore;
use std::path::Path;

/// Identifies the question, so asking again replaces it.
struct DiskChangesNotification;

impl NotatusWindow {
    /// Looks for changes made while another program had the focus, so they
    /// are noticed before anyone draws on an old version.
    pub(super) fn check_for_disk_changes(&mut self, cx: &mut Context<Self>) {
        let Some((folder, stamp)) = self
            .project_location
            .path()
            .map(Path::to_path_buf)
            .zip(self.autosave.stamp.clone())
        else {
            return;
        };
        let look = cx.background_executor().spawn({
            let stamp = stamp.clone();
            async move { LocalProjectStore::new(folder).changed_files(&stamp) }
        });
        cx.spawn(async move |this, cx| {
            // A folder that cannot be read says so when it is saved to.
            let Ok(changed) = look.await else { return };
            let _ = this.update(cx, |this, cx| {
                // A save or another project since then has its own stamp.
                if this.autosave.is_saving() || this.autosave.stamp.as_ref() != Some(&stamp) {
                    return;
                }
                match (changed.is_empty(), this.autosave.changed_on_disk) {
                    (false, false) => this.ask_about_disk_changes(cx),
                    // The files were put back as they were.
                    (true, true) => {
                        this.settle_disk_changes(cx);
                        this.status_message = None;
                        this.schedule_autosave(cx);
                        cx.notify();
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// Stops saving and asks which version to keep. The question can be
    /// dismissed: nothing is overwritten meanwhile, and saving asks again.
    pub(super) fn ask_about_disk_changes(&mut self, cx: &mut Context<Self>) {
        self.autosave.changed_on_disk = true;
        self.status_message = Some("Saving is paused: the project changed on disk".to_string());
        let message = if self.state.is_dirty() {
            "Another program changed its files, and you have unsaved changes. Pick a version; \
             the other one is kept in the project's recovery folder."
        } else {
            "Another program changed its files. Load them to carry on from there."
        };
        let view = cx.weak_entity();
        let handle = self.window_handle;
        // Notifications live in the window's root; reach it after this
        // update, as the window may be mid-update now.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(
                    Notification::warning(message)
                        .id::<DiskChangesNotification>()
                        .title("The project changed on disk")
                        .autohide(false)
                        .content(move |_, _, _| answers(view.clone())),
                    cx,
                );
            });
        });
        cx.notify();
    }

    /// Takes the question away once it is settled.
    pub(super) fn settle_disk_changes(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.autosave.changed_on_disk) {
            return;
        }
        // Edits made while saving was paused are due again.
        self.autosave.scheduled_revision = None;
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.remove_notification::<DiskChangesNotification>(cx);
            });
        });
    }
}

fn answers(view: gpui::WeakEntity<NotatusWindow>) -> AnyElement {
    let answer =
        |id: &'static str,
         label: &'static str,
         act: fn(gpui::WeakEntity<NotatusWindow>, &mut Window, &mut App)| {
            let view = view.clone();
            div().debug_selector(|| id.into()).child(
                Button::new(id)
                    .small()
                    .label(label)
                    .on_click(move |_, window, cx| act(view.clone(), window, cx)),
            )
        };
    div()
        .flex()
        .gap_2()
        .pt_2()
        .child(answer(
            "disk-changes-load",
            "Load disk version",
            reload_project,
        ))
        .child(answer("disk-changes-keep", "Keep mine", |view, _, cx| {
            let _ = view.update(cx, |notatus, cx| {
                notatus.save_with(Overwrite::AfterBackup, cx);
            });
        }))
        .into_any_element()
}
