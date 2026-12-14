//! Leaving the current project: closing the window, or opening or creating
//! another project.
//!
//! All three go through [`NotatusWindow::leave`], so each keeps the work the
//! same way. Pending changes in a project folder are saved first, and a
//! project that was never saved to a folder asks before it is discarded.

use crate::app::project_commands::{prompt_for_new_project, prompt_for_open_project};
use crate::app::project_session::ProjectLocation;
use crate::app::window::NotatusWindow;
use gpui::{Context, ParentElement as _, Window};
use gpui_component::WindowExt as _;
use gpui_component::dialog::DialogButtonProps;

/// Why the project is being left, and so what comes next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Leave {
    Close,
    New,
    Open,
}

impl Leave {
    fn saving_message(self) -> &'static str {
        match self {
            Self::Close => "Saving before closing…",
            Self::New | Self::Open => "Saving this project first…",
        }
    }

    fn discard_text(self) -> &'static str {
        match self {
            Self::Close => "Discard and close",
            Self::New | Self::Open => "Discard changes",
        }
    }
}

impl NotatusWindow {
    /// Goes on to `leave` once nothing would be lost: right away when
    /// everything is saved, after a save when the project has a folder, and
    /// after asking when it has none.
    pub(super) fn leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_pending_work() {
            return self.go_on_to(leave, cx);
        }
        match self.project_location {
            ProjectLocation::Local(_) => {
                self.save_then_leave(leave, cx);
                self.status_message = Some(leave.saving_message().to_string());
                cx.notify();
            }
            ProjectLocation::Unsaved => self.confirm_discard(leave, window, cx),
        }
    }

    /// Does what leaving was for. Nothing is checked again, so call it only
    /// when the work is saved or the person chose to discard it.
    pub(super) fn go_on_to(&mut self, leave: Leave, cx: &mut Context<Self>) {
        let start_picker = match leave {
            Leave::Close => return self.close_window(cx),
            Leave::New => prompt_for_new_project,
            Leave::Open => prompt_for_open_project,
        };
        let view = cx.weak_entity();
        let handle = self.window_handle;
        // The pickers update this view, so wait for this update to end.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| start_picker(view, window, cx));
        });
    }

    fn confirm_discard(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .confirm()
                .title("Leave without saving?")
                .child(
                    "This project has never been saved to a folder, so leaving it \
                     discards it. Use Save as to keep it.",
                )
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(leave.discard_text())
                        .cancel_text("Cancel"),
                )
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |notatus, cx| notatus.go_on_to(leave, cx));
                    true
                })
        });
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
                            let _ = view.update(cx, |notatus, cx| notatus.go_on_to(leave, cx));
                            true
                        })
                });
            });
        });
    }
}
