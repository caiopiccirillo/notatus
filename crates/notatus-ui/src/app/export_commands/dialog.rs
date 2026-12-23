//! The export dialog: formats, which media, and what will be written.
//!
//! The dialog layer rebuilds its content on every render, so the content
//! reads the window's options and dataset each time rather than keeping a
//! copy that could drift.

use super::options::{ExportFormat, ExportOptions};
use super::runner::export_annotations;
use crate::app::helpers::{
    annotation_count_label, fact_list, label_count_label, media_count_label, plural, section_title,
    themed,
};
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{App, IntoElement, SharedString, Window, div, px};
use gpui_component::WindowExt as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_component::switch::Switch;
use notatus_export::{AnnotationFilter, ExportCounts};

pub(in crate::app) fn open_export_dialog(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    // Enter presses the focused button, and the dialog would focus the first
    // format checkbox, which ignores it; focus starts on exporting instead.
    let export_focus = cx.focus_handle();
    let export_button_focus = export_focus.clone();
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let export_view = view.clone();
        let content = view
            .upgrade()
            .map(|notatus| {
                export_dialog_content(&ExportSummary::of(notatus.read(cx)), view.clone())
                    .into_any_element()
            })
            .unwrap_or_else(|| div().into_any_element());
        // Both fill their parent, so each needs one that fits it.
        let footer = DialogFooter::new()
            .child(
                div()
                    .flex_none()
                    .child(DialogClose::new().trigger(|button| button.label("Cancel"))),
            )
            .child(
                div().flex_none().child(
                    DialogAction::new().child(
                        Button::new("export-choose-folder")
                            .primary()
                            .label("Choose folder and export")
                            .track_focus(&export_button_focus),
                    ),
                ),
            );
        dialog
            .width(px(440.0))
            .title("Export annotations")
            .child(content)
            .footer(footer)
            .on_ok(move |_, window, cx| {
                window.close_dialog(cx);
                export_annotations(export_view.clone(), window, cx);
                false
            })
    });
    export_focus.focus(window, cx);
}

/// What the dialog shows, read from the window.
struct ExportSummary {
    options: ExportOptions,
    counts: ExportCounts,
    /// All media in the project, exported or not.
    media: usize,
    labels: usize,
}

impl ExportSummary {
    fn of(notatus: &NotatusWindow) -> Self {
        let dataset = notatus.state.dataset();
        let options = notatus.export;
        Self {
            options,
            counts: ExportCounts::of(
                dataset,
                &AnnotationFilter::ready_for_training(notatus.state.review_policy()),
                options.finished_only,
            ),
            media: dataset.assets.len(),
            labels: dataset.labels.len(),
        }
    }

    /// What will be written, naming only what the chosen formats hold.
    fn facts(&self) -> Vec<(&'static str, String)> {
        let media = media_count_label(self.media);
        let exported = self.counts.media - self.held_back();
        let mut facts = vec![(
            "Media",
            match (self.options.finished_only, self.held_back()) {
                (false, 0) => media,
                (true, 0) => format!("{exported} done, of {media}"),
                (false, _) => format!("{exported} reviewed, of {media}"),
                (true, _) => format!("{exported} done and reviewed, of {media}"),
            },
        )];
        if self.options.has_object_format() {
            facts.push(("Objects", annotation_count_label(self.counts.annotations)));
        }
        if self.options.classifications {
            facts.push(("Image labels", self.counts.image_labels.to_string()));
        }
        facts.push(("Labels", label_count_label(self.labels)));
        facts.push(("Formats", self.options.formats_label()));
        facts
    }

    /// Media the chosen formats leave out until their annotations are
    /// reviewed.
    fn held_back(&self) -> usize {
        match self.options.has_object_format() {
            true => self.counts.held_back,
            false => 0,
        }
    }

    /// What stays behind and why, so the counts above need no guessing.
    fn left_out_message(&self) -> String {
        let mut left_out = Vec::new();
        if self.held_back() > 0 {
            left_out.push(format!(
                "{} left out until {} on them {} reviewed.",
                media_count_label(self.held_back()),
                annotation_count_label(self.counts.unreviewed),
                if self.counts.unreviewed == 1 {
                    "is"
                } else {
                    "are"
                },
            ));
        }
        let labels = self.counts.unreviewed_image_labels;
        if labels > 0 && self.options.classifications {
            left_out.push(format!(
                "{labels} image label{} waiting for review left out.",
                plural(labels)
            ));
        }
        if left_out.is_empty() {
            return "Rejected annotations are left out.".to_string();
        }
        left_out.join(" ")
    }
}

fn export_dialog_content(
    summary: &ExportSummary,
    view: gpui::WeakEntity<NotatusWindow>,
) -> impl IntoElement {
    let left_out = summary.left_out_message();
    let formats = ExportFormat::ALL.into_iter().map(|format| {
        let view = view.clone();
        Checkbox::new(SharedString::from(format!("export-format-{format:?}")))
            .checked(summary.options.includes(format))
            .label(format.title())
            .child(themed(move |theme| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format.description())
            }))
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |notatus, cx| notatus.toggle_export_format(format, cx));
            })
    });

    div()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(section_title("Formats"))
                .children(formats),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child("Only media marked done"))
                        .child(themed(|theme| {
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Unfinished images would be exported as empty")
                        })),
                )
                .child(
                    Switch::new("export-finished-only")
                        .accessibility_label("Only media marked done")
                        .checked(summary.options.finished_only)
                        .on_click(move |_, _, cx| {
                            let _ = view
                                .update(cx, |notatus, cx| notatus.toggle_export_finished_only(cx));
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("Will export"))
                .child(
                    summary
                        .facts()
                        .into_iter()
                        .fold(fact_list(120.0), |list, (name, value)| {
                            list.fact(name, value)
                        }),
                )
                .child(themed(move |theme| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(left_out)
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(options: ExportOptions) -> ExportSummary {
        ExportSummary {
            options,
            counts: ExportCounts {
                media: 4,
                held_back: 3,
                annotations: 3,
                image_labels: 2,
                unreviewed: 4,
                unreviewed_image_labels: 1,
            },
            media: 5,
            labels: 2,
        }
    }

    #[test]
    fn facts_describe_the_selected_media() {
        assert_eq!(
            summary(ExportOptions::default()).facts()[..3],
            [
                ("Media", "1 done and reviewed, of 5 media".to_string()),
                ("Objects", "3 annotations".to_string()),
                ("Image labels", "2".to_string()),
            ]
        );
    }

    #[test]
    fn facts_skip_what_the_formats_do_not_hold() {
        let names = |options| -> Vec<_> {
            summary(options)
                .facts()
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };

        let boxes_only = ExportOptions {
            classifications: false,
            ..Default::default()
        };
        assert!(!names(boxes_only).contains(&"Image labels"));
        let image_labels_only = ExportOptions {
            yolo: false,
            coco: false,
            ..Default::default()
        };
        assert!(!names(image_labels_only).contains(&"Objects"));
    }

    #[test]
    fn media_waiting_for_review_are_counted() {
        assert_eq!(
            summary(ExportOptions::default()).left_out_message(),
            "3 media left out until 4 annotations on them are reviewed. \
             1 image label waiting for review left out."
        );
        // Image labels stand on their own.
        let image_labels_only = ExportOptions {
            yolo: false,
            coco: false,
            ..Default::default()
        };
        let summary = summary(image_labels_only);
        assert_eq!(summary.facts()[0].1, "4 done, of 5 media");
        assert_eq!(
            summary.left_out_message(),
            "1 image label waiting for review left out."
        );
    }
}
