use crate::AnnotationTool;
use crate::app::helpers::{
    annotation_count_label, asset_display_name, canvas_message, model_confidence_label,
};
use crate::app::project_session::ProjectLocation;
use crate::app::window::NotatusWindow;
use crate::app::{CanvasImageLayout, DEFAULT_LABEL_COLOR, SharedImageLayout};
use gpui::prelude::*;
use gpui::{AvailableSpace, Context, Entity, IntoElement, ObjectFit, Role, SharedString, div, img};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use notatus_core::{AnnotationRecord, AssetLocation, AssetRecord, ReviewState};
use std::path::PathBuf;

mod color;
mod hit_test;
mod interaction;
mod layout;
mod overlay;
mod recent_images;

pub(super) use recent_images::RecentImages;

use crate::app::tools::{CanvasViewport, DrawingState, PolygonDrawingState, TOOLBAR_SPACE};
use crate::app::view_options::CanvasViewOptions;
use interaction::attach_canvas_interactions;
use layout::{apply_viewport_to_bounds, compute_image_bounds};
use overlay::{
    AnnotationOverlay, OverlayReview, paint_annotations, paint_crosshair, paint_drawing_preview,
    paint_polygon_preview,
};

impl NotatusWindow {
    pub(super) fn canvas_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_asset = self.selected_asset();
        let drawing = self.tools.draw_box;
        let polygon_drawing = self
            .tools
            .draw_polygon
            .as_ref()
            .or_else(|| {
                // Still in view while another tool is in use.
                self.tools.kept_polygon(selected_asset?.id)
            })
            .cloned();
        let canvas_image_layout = self.canvas_image_layout.clone();
        let annotations: Vec<_> = selected_asset
            .map(|asset| self.state.annotations_on(asset.id))
            .unwrap_or_default();
        let options = self.view_options;
        let state_labels: Vec<_> = annotations
            .iter()
            .filter(|_| !options.hide_annotations)
            .map(|ann| {
                let label = self.state.dataset().label_by_id(ann.label_id);
                let color = label
                    .and_then(|l| l.color.as_deref())
                    .unwrap_or(DEFAULT_LABEL_COLOR);
                let selected = self.state.selected_annotation() == Some(ann.id);
                AnnotationOverlay {
                    id: ann.id,
                    geometry: ann.geometry.clone(),
                    color: color.to_string(),
                    selected,
                    hovered: self.hovered_annotation == Some(ann.id),
                    label: options
                        .show_labels
                        .then(|| label.map(|l| annotation_tag(&l.name, ann)))
                        .flatten(),
                    dimmed: options.focus_selected
                        && self.state.selected_annotation().is_some()
                        && !selected,
                    review: OverlayReview::of(ann, self.state.review_policy()),
                }
            })
            .collect();
        let active_tool = self.state.active_tool();
        let viewport = self.tools.viewport;
        let canvas_cursor = if self.tools.space_held && self.tools.pan.is_none() {
            Some(gpui::CursorStyle::OpenHand)
        } else {
            self.canvas_cursor
        };
        let has_media = !self.state.dataset().assets.is_empty();
        let preview_color = self
            .selected_label()
            .and_then(|l| l.color.as_deref())
            .unwrap_or(DEFAULT_LABEL_COLOR)
            .to_string();
        let view = cx.weak_entity();
        let colors = cx.theme().colors;

        // The canvas fills the whole center panel, with the toolbar floating
        // over it.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.muted)
            .overflow_hidden()
            .relative()
            .when_some(selected_asset, |canvas, asset| {
                canvas.child(interactive_image_canvas(InteractiveImageCanvas {
                    asset,
                    images: self.images.clone(),
                    view,
                    drawing,
                    polygon_drawing,
                    shared_image_layout: canvas_image_layout,
                    annotations: &state_labels,
                    active_tool,
                    viewport,
                    canvas_cursor,
                    preview_color: preview_color.clone(),
                    options,
                    crosshair: (options.crosshair
                        && matches!(
                            active_tool,
                            AnnotationTool::DrawBox | AnnotationTool::DrawPolygon
                        ))
                    .then_some(self.tools.pointer_image_pos)
                    .flatten(),
                }))
            })
            .when(selected_asset.is_none(), |canvas| {
                canvas.child(canvas_empty_state(has_media, self.recent_projects()))
            })
            .child(self.canvas_toolbar(cx))
    }
}

/// Label tag text: the review outcome once decided, and for a model's
/// suggestion still waiting for review, the model's confidence, so
/// suggestions stand apart from boxes a person drew.
fn annotation_tag(name: &str, annotation: &AnnotationRecord) -> SharedString {
    match annotation.review_state {
        ReviewState::Accepted => format!("{name} ✓").into(),
        ReviewState::Rejected => format!("{name} ✗").into(),
        ReviewState::Draft | ReviewState::Reviewed => match model_confidence_label(annotation) {
            Some(confidence) => format!("{name} {confidence}").into(),
            None => SharedString::from(name.to_string()),
        },
    }
}

/// Guides a new project to its first image, with the keys that do the same, or
/// back to a recent project.
fn canvas_empty_state(has_media: bool, recent: Vec<PathBuf>) -> impl IntoElement {
    use crate::app::actions::{self, CommandPalette, ImportFolder, ImportMedia, OpenProject};
    use gpui::Action as _;
    use gpui_component::empty::{
        Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
        EmptyTitle,
    };

    let (title, description) = if has_media {
        (
            "Select media to annotate",
            "Pick an image from the Media list, or press D to start with the first one.",
        )
    } else {
        (
            "Import images to start annotating",
            "Labels can be created while you draw.",
        )
    };
    // Each button's tooltip shows its key, as bound on this platform.
    let action_button = |id: &'static str, label: &'static str, action: Box<dyn gpui::Action>| {
        Button::new(id)
            .small()
            .label(label)
            .tooltip_with_action(label, action.as_ref(), Some(actions::CONTEXT))
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
    };

    Empty::new()
        .header(
            EmptyHeader::new()
                .media(
                    EmptyMedia::new()
                        .with_variant(EmptyMediaVariant::Icon)
                        .child(Icon::new(IconName::GalleryVerticalEnd)),
                )
                .title(EmptyTitle::new().child(title))
                .description(EmptyDescription::new().child(description)),
        )
        .content(
            EmptyContent::new()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            action_button(
                                "empty-import",
                                "Import images",
                                ImportMedia.boxed_clone(),
                            )
                            .primary(),
                        )
                        .child(action_button(
                            "empty-import-folder",
                            "Import folder",
                            ImportFolder.boxed_clone(),
                        ))
                        .when(!has_media, |row| {
                            row.child(action_button(
                                "empty-open",
                                "Open project",
                                OpenProject.boxed_clone(),
                            ))
                        })
                        .child(action_button(
                            "empty-palette",
                            "Commands",
                            CommandPalette.boxed_clone(),
                        )),
                )
                .when(!has_media && !recent.is_empty(), |content| {
                    content.child(recent_project_list(recent))
                }),
        )
}

/// The latest projects, to carry on where someone left off.
fn recent_project_list(recent: Vec<PathBuf>) -> impl IntoElement {
    use crate::app::actions::OpenRecentProject;
    use gpui::Action as _;

    const SHOWN: usize = 4;
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .pt_2()
        .child("Recent projects")
        .children(
            recent
                .into_iter()
                .take(SHOWN)
                .enumerate()
                .map(|(row, folder)| {
                    let name = ProjectLocation::local(&folder).display_name();
                    Button::new(("empty-recent", row))
                        .small()
                        .link()
                        .label(name)
                        .tooltip(folder.display().to_string())
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(
                                OpenRecentProject(folder.clone()).boxed_clone(),
                                cx,
                            )
                        })
                }),
        )
}

struct InteractiveImageCanvas<'a> {
    asset: &'a AssetRecord,
    images: Entity<RecentImages>,
    view: gpui::WeakEntity<NotatusWindow>,
    drawing: Option<DrawingState>,
    polygon_drawing: Option<PolygonDrawingState>,
    shared_image_layout: SharedImageLayout,
    annotations: &'a [AnnotationOverlay],
    active_tool: AnnotationTool,
    viewport: CanvasViewport,
    canvas_cursor: Option<gpui::CursorStyle>,
    preview_color: String,
    options: CanvasViewOptions,
    crosshair: Option<(f64, f64)>,
}

fn interactive_image_canvas(args: InteractiveImageCanvas<'_>) -> impl IntoElement {
    let InteractiveImageCanvas {
        asset,
        images,
        view,
        drawing,
        polygon_drawing,
        shared_image_layout,
        annotations,
        active_tool,
        viewport,
        canvas_cursor,
        preview_color,
        options,
        crosshair,
    } = args;

    let image_path = match &asset.location {
        AssetLocation::LocalPath { path } => PathBuf::from(path),
        AssetLocation::S3Object { .. } => PathBuf::new(),
    };
    let img_width = asset.dimensions.width as f64;
    let img_height = asset.dimensions.height as f64;
    let annotations = annotations.to_vec();
    let annotations_for_paint = annotations.clone();

    let layout_for_prepaint = shared_image_layout.clone();
    let image = img(image_path.clone())
        .image_cache(&images)
        .debug_selector(|| "canvas-image".into())
        .with_loading(|| canvas_message("Loading image").into_any_element())
        .with_fallback(|| canvas_message("Unable to load selected image").into_any_element());

    let canvas = div()
        .id("image-canvas")
        .role(Role::Canvas)
        .aria_label(format!(
            "{}, {}",
            asset_display_name(asset),
            annotation_count_label(annotations.len())
        ))
        .size_full()
        .when_some(canvas_cursor, |canvas, cursor| canvas.cursor(cursor))
        .relative()
        .child(
            gpui::canvas(
                move |bounds, window, cx| {
                    let fit_bounds =
                        compute_image_bounds(bounds, TOOLBAR_SPACE, img_width, img_height);
                    let img_bounds = apply_viewport_to_bounds(fit_bounds, viewport);
                    let before = layout_for_prepaint.borrow_mut().replace(CanvasImageLayout {
                        fit_bounds,
                        image_bounds: img_bounds,
                    });
                    if before.is_none_or(|before| before.fit_bounds != fit_bounds) {
                        // The status bar was built before this and shows the
                        // zoom. gpui drops a notify made while drawing.
                        let view = window.current_view();
                        cx.defer(move |cx| cx.notify(view));
                    }
                    // Placed here, in the frame that works out its bounds, so
                    // the picture and the boxes over it cannot come apart.
                    let mut image = image
                        .w(img_bounds.size.width)
                        .h(img_bounds.size.height)
                        .object_fit(ObjectFit::Fill)
                        .into_any_element();
                    image.prepaint_as_root(
                        img_bounds.origin,
                        img_bounds.size.map(AvailableSpace::Definite),
                        window,
                        cx,
                    );
                    (image, img_bounds)
                },
                move |_bounds, (mut image, img_bounds), window, cx| {
                    image.paint(window, cx);
                    paint_annotations(
                        &annotations_for_paint,
                        img_bounds,
                        img_width,
                        img_height,
                        options.fill_opacity,
                        window,
                        cx,
                    );
                    if let Some(pos) = crosshair {
                        paint_crosshair(pos, img_bounds, img_width, img_height, window);
                    }
                    if let Some(drawing) = drawing {
                        paint_drawing_preview(
                            drawing,
                            img_bounds,
                            img_width,
                            img_height,
                            &preview_color,
                            window,
                        );
                    }
                    if let Some(polygon_drawing) = &polygon_drawing {
                        paint_polygon_preview(
                            polygon_drawing,
                            img_bounds,
                            img_width,
                            img_height,
                            &preview_color,
                            window,
                        );
                    }
                },
            )
            .size_full()
            .absolute()
            .top_0()
            .left_0(),
        );

    attach_canvas_interactions(canvas, active_tool, view, shared_image_layout, annotations)
}
