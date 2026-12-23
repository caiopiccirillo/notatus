//! Leaving the current project: closing the window, or opening or creating
//! another project.
//!
//! All three go through [`NotatusWindow::leave`], so each keeps the work the
//! same way. Pending changes in a project folder are saved first, and a
//! project that was never saved to a folder asks before it is discarded.

use crate::app::project_commands::{
    open_recent_project, prompt_for_new_project, prompt_for_open_project, save_project_then,
};
use crate::app::project_session::ProjectLocation;
use crate::app::unsaved_projects::UnsavedCopy;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Context, Window, div};
use gpui_component::WindowExt as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::dialog::{DialogAction, DialogButtonProps, DialogClose, DialogFooter};
use std::path::PathBuf;

/// Why the project is being left, and so what comes next.
#[derive(Clone)]
pub(super) enum Leave {
    Close,
    New,
    Open,
    /// Open the project in this folder, without asking for one.
    OpenRecent(PathBuf),
    /// Go on with a project an earlier session left unsaved.
    Restore(UnsavedCopy),
}

impl Leave {
    fn saving_message(&self) -> &'static str {
        match self {
            Self::Close => "Saving before closing…",
            Self::New | Self::Open | Self::OpenRecent(_) | Self::Restore(_) => {
                "Saving this project first…"
            }
        }
    }

    fn discard_text(&self) -> &'static str {
        match self {
            Self::Close => "Discard and close",
            Self::New | Self::Open | Self::OpenRecent(_) | Self::Restore(_) => "Discard changes",
        }
    }
}

impl NotatusWindow {
    /// Goes on to `leave` once nothing would be lost: right away when
    /// everything is saved, after a save when the project has a folder, and
    /// after asking when it has none.
    pub(super) fn leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        // Another project can replace this one while its copy is exported,
        // but the export ends with the window.
        if matches!(leave, Leave::Close) && self.is_exporting() {
            return self.confirm_stop_export(window, cx);
        }
        if !self.has_pending_work() {
            return self.go_on_to(leave, cx);
        }
        match self.project_location {
            ProjectLocation::Local(_) => {
                self.status_message = Some(leave.saving_message().to_string());
                self.save_then_leave(leave, cx);
                cx.notify();
            }
            ProjectLocation::Unsaved => self.confirm_discard(leave, window, cx),
        }
    }

    /// Does what leaving was for. Nothing is checked again, so call it only
    /// when the work is saved or the person chose to discard it.
    pub(super) fn go_on_to(&mut self, leave: Leave, cx: &mut Context<Self>) {
        if matches!(leave, Leave::Close) {
            return self.close_window(cx);
        }
        self.autosave.may_leave_at = Some(self.state.revision());
        let view = cx.weak_entity();
        let handle = self.window_handle;
        // These update this view, so wait for this update to end.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| match leave {
                Leave::Close => {}
                Leave::New => prompt_for_new_project(view, window, cx),
                Leave::Open => prompt_for_open_project(view, window, cx),
                Leave::OpenRecent(folder) => open_recent_project(view, folder, window, cx),
                Leave::Restore(copy) => {
                    let _ = view.update(cx, |notatus, cx| {
                        notatus.restore_unsaved(copy, window, cx);
                    });
                }
            });
        });
    }

    fn confirm_stop_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .title("Stop the export?")
                .child("An export is still running, and closing the window stops it.")
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("Stop and close")
                        .cancel_text("Keep exporting"),
                )
                .on_ok(move |_, window, cx| {
                    // Leaving may ask about unsaved work next, so this
                    // dialog has to be gone first.
                    window.close_dialog(cx);
                    let _ = view.update(cx, |notatus, cx| {
                        notatus.export_job = None;
                        notatus.leave(Leave::Close, window, cx);
                    });
                    false
                })
        });
    }

    /// Asks what to do with a project that has no folder to save to.
    fn confirm_discard(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        // Enter presses the focused button, and the dialog would focus
        // "Don't save" first, so focus starts on the answer that keeps the work.
        let save_focus = cx.focus_handle();
        let save_button_focus = save_focus.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let save_view = view.clone();
            let discard_view = view.clone();
            let save_leave = leave.clone();
            let discard_leave = leave.clone();
            // Discard sits apart from the other two, away from the answer
            // most people want.
            let footer = DialogFooter::new()
                .child(Button::new("leave-discard").label("Don't save").on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        let leave = discard_leave.clone();
                        let _ = discard_view.update(cx, |notatus, cx| notatus.go_on_to(leave, cx));
                    },
                ))
                .child(div().flex_1())
                // Both fill their parent, so each needs one that fits it.
                .child(
                    div()
                        .flex_none()
                        .child(DialogClose::new().trigger(|button| button.label("Cancel"))),
                )
                .child(
                    div().flex_none().child(
                        DialogAction::new().child(
                            Button::new("leave-save")
                                .primary()
                                .label("Save as…")
                                .track_focus(&save_button_focus),
                        ),
                    ),
                );
            dialog
                .title("Save this project first?")
                .child("It has never been saved to a folder, so its changes would be lost.")
                .footer(footer)
                .on_ok(move |_, window, cx| {
                    save_project_then(save_view.clone(), Some(save_leave.clone()), window, cx);
                    true
                })
        });
        save_focus.focus(window, cx);
    }

    pub(super) fn confirm_leave_after_failed_save(
        &mut self,
        leave: Leave,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.open_alert_dialog(cx, move |dialog, _, _| {
                    let view = view.clone();
                    let leave = leave.clone();
                    dialog
                        .confirm()
                        .title("Couldn't save the project")
                        .child(format!(
                            "{error}\n\nLeaving now loses the changes made since the last save."
                        ))
                        .button_props(
                            DialogButtonProps::default()
                                .ok_text(leave.discard_text())
                                .cancel_text("Keep open"),
                        )
                        .on_ok(move |_, _, cx| {
                            let leave = leave.clone();
                            let _ = view.update(cx, |notatus, cx| notatus.go_on_to(leave, cx));
                            true
                        })
                });
            });
        });
    }
}
