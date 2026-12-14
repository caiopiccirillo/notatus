use crate::app::actions::{
    self, DoneAndNext, FitCanvas, NextMedia, PreviousMedia, StopModelRun, ToggleMediaDone,
};
use crate::app::export_commands::ExportProgress;
use crate::app::helpers::plural;
use crate::app::model_run::ModelProgress;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Action, IntoElement, Role, Window, div, px};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::progress::Progress;
use gpui_component::status_bar::StatusBar;
use gpui_component::{Icon, IconName, Selectable as _, Sizable as _};
use notatus_core::AssetStatus;

impl NotatusWindow {
    /// Feedback on the left, media navigation in the middle, and the model
    /// run and zoom on the right.
    pub(super) fn status_bar(&self, window: &Window) -> impl IntoElement {
        // Equal sides keep the navigation centered under the canvas whether
        // or not a message or a model run is showing; StatusBar alone
        // centers its middle only while both ends have content.
        let side = || {
            div()
                .flex_1()
                .flex_basis(px(0.0))
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
        };
        let left = side().when_some(self.status_message.clone(), |side, message| {
            side.child(
                div()
                    .id("status-message")
                    .role(Role::Status)
                    .truncate()
                    .child(message),
            )
        });
        let right = side()
            .justify_end()
            .when_some(self.export_progress(), |side, progress| {
                side.child(export_progress(progress))
            })
            .when_some(self.model_run.progress(), |side, progress| {
                side.child(model_progress(progress))
            })
            .when_some(self.zoom_percent(window), |side, percent| {
                side.child(
                    Button::new("status-zoom")
                        .small()
                        .ghost()
                        .label(format!("{percent}%"))
                        .accessibility_label(format!("Zoom {percent}%"))
                        .tooltip_with_action("Fit image", &FitCanvas, Some(actions::CONTEXT))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(FitCanvas.boxed_clone(), cx)
                        }),
                )
            });
        StatusBar::new().h(px(36.0)).px_3().child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .child(left)
                .child(div().flex_none().child(self.media_controls()))
                .child(right),
        )
    }

    /// Previous/next media, progress, and the done toggle, centered in the bar.
    fn media_controls(&self) -> impl IntoElement {
        // The empty canvas guides a project without media.
        let Some(progress) = self.progress_summary() else {
            return div().into_any_element();
        };
        let done = self
            .selected_asset()
            .is_some_and(|asset| asset.status == AssetStatus::Done);
        let has_asset = self.state.selected_asset().is_some();

        div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(action_button(
                "status-previous",
                IconName::ChevronLeft,
                "Previous media",
                PreviousMedia,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .child(progress)
                    .child(progress_bar(
                        "media-progress-bar",
                        "Media done",
                        self.state.index().done_media,
                        self.state.dataset().assets.len(),
                    )),
            )
            .child(action_button(
                "status-next",
                IconName::ChevronRight,
                "Next media",
                NextMedia,
            ))
            .when(has_asset, |row| {
                row.child(
                    Button::new("status-done")
                        .small()
                        .ghost()
                        .icon(Icon::new(IconName::CircleCheck))
                        .label(if done { "Done" } else { "Mark done" })
                        .selected(done)
                        .tooltip_with_action(
                            "Toggle done",
                            &ToggleMediaDone,
                            Some(actions::CONTEXT),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(ToggleMediaDone.boxed_clone(), cx)
                        }),
                )
                .child(
                    Button::new("status-done-next")
                        .small()
                        .primary()
                        .label("Done & next")
                        .tooltip_with_action(
                            "Mark done and go to next pending",
                            &DoneAndNext,
                            Some(actions::CONTEXT),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(DoneAndNext.boxed_clone(), cx)
                        }),
                )
            })
            .into_any_element()
    }

    /// Where the current media sits and how many are done. The annotation
    /// and review counts are in the Annotations tab.
    pub(super) fn progress_summary(&self) -> Option<String> {
        let assets = &self.state.dataset().assets;
        if assets.is_empty() {
            return None;
        }
        let done = self.state.index().done_media;
        let position = self
            .state
            .selected_asset()
            .and_then(|id| assets.iter().position(|asset| asset.id == id))
            .map(|index| format!("{} of {}", index + 1, assets.len()))
            .unwrap_or_else(|| format!("{} media", assets.len()));
        Some(format!("{position} · {done} done"))
    }
}

/// A compact icon button that dispatches `action`, with its shortcut in the tooltip.
fn action_button<A: Action>(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    action: A,
) -> Button {
    Button::new(id)
        .small()
        .ghost()
        .icon(Icon::new(icon))
        .tooltip_with_action(tooltip, &action, Some(actions::CONTEXT))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// How much of `total` is done, as a short bar.
fn progress_bar(id: &'static str, name: &'static str, done: usize, total: usize) -> Progress {
    let fraction = if total == 0 {
        0.0
    } else {
        done as f32 / total as f32
    };
    Progress::new(id)
        .accessibility_label(name)
        .w(px(96.0))
        .value(fraction * 100.0)
}

/// How many of an export's images are copied.
fn export_progress(progress: ExportProgress) -> impl IntoElement {
    div()
        .id("export-progress")
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(gpui_kit_assets::IconName::Download).xsmall())
        .child(format!("Exporting {}/{}", progress.done, progress.total))
        .child(progress_bar(
            "export-progress-bar",
            "Images exported",
            progress.done,
            progress.total,
        ))
}

/// How far a model run is, with a button to stop it.
fn model_progress(progress: ModelProgress) -> impl IntoElement {
    div()
        .id("model-progress")
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(gpui_kit_assets::IconName::Sparkles).xsmall())
        .child(format!(
            "Model {}/{} · {} suggestion{}",
            progress.done,
            progress.total,
            progress.added,
            plural(progress.added)
        ))
        .child(progress_bar(
            "model-progress-bar",
            "Media the model has run on",
            progress.done,
            progress.total,
        ))
        .child(
            Button::new("model-stop")
                .small()
                .ghost()
                .icon(Icon::new(gpui_kit_assets::IconName::CircleStop))
                .tooltip("Stop after the current image")
                .on_click(|_, window, cx| window.dispatch_action(StopModelRun.boxed_clone(), cx)),
        )
}
