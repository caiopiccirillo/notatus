//! The Details tab: the project, the dataset's totals, and the current media.

use crate::app::actions::ToggleSecondCheck;
use crate::app::helpers::{
    annotation_count_label, asset_dimensions_label, asset_display_name, asset_kind_label,
    dataset_split_label, fact_list, label_count_label, media_count_label, section_title, themed,
};
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Action as _, App, IntoElement, div};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme as _, Sizable as _};
use notatus_core::ReviewPolicy;

impl NotatusWindow {
    pub(super) fn details_panel_content(&self, cx: &App) -> impl IntoElement {
        let dataset = self.state.dataset();
        let index = self.state.index();
        let (done, to_review) = (index.done_media, index.to_review);

        let project = fact_list(96.0)
            .fact("Location", self.project_location.display_name())
            .fact(
                "Created",
                dataset.manifest.project.created_at.date().to_string(),
            );
        let totals = fact_list(96.0)
            .fact(
                "Media",
                format!("{} · {done} done", media_count_label(dataset.assets.len())),
            )
            .fact("Labels", label_count_label(dataset.labels.len()))
            .fact(
                "Annotations",
                annotation_count_label(dataset.annotations.len()),
            )
            .fact("Image labels", dataset.classifications.len().to_string())
            .fact("To review", to_review.to_string());

        div()
            .size_full()
            .overflow_y_scrollbar()
            .p_4()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                details_section("Project")
                    .child(
                        Input::new(&self.project_name_input)
                            .aria_label("Project name")
                            .small()
                            .w_full(),
                    )
                    .child(project)
                    .child(second_check_switch(
                        self.state.review_policy() == ReviewPolicy::Everything,
                    )),
            )
            .child(details_section("Dataset").child(totals))
            .when_some(self.selected_asset(), |panel, asset| {
                panel.child(
                    details_section("Media").child(
                        fact_list(96.0)
                            .fact("Name", asset_display_name(asset))
                            .fact("Type", asset_kind_label(&asset.kind))
                            .fact("Size", asset_dimensions_label(asset))
                            .fact("Split", dataset_split_label(&asset.split))
                            .fact("Location", asset.location.display_path().into_owned()),
                    ),
                )
            })
            .text_sm()
            .text_color(cx.theme().foreground)
    }
}

/// The project's choice of whose shapes need a review, where its other
/// properties are.
fn second_check_switch(on: bool) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().text_sm().child("Second check"))
                .child(themed(|theme| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Someone else reviews the shapes people draw")
                })),
        )
        .child(
            Switch::new("second-check")
                .accessibility_label("Second check")
                .checked(on)
                .on_click(|_, window, cx| {
                    window.dispatch_action(ToggleSecondCheck.boxed_clone(), cx)
                }),
        )
}

fn details_section(title: &'static str) -> gpui::Div {
    div().flex().flex_col().gap_2().child(section_title(title))
}
