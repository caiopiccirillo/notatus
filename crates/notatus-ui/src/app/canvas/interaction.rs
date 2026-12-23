use super::hit_test::{BboxHitTarget, hit_test_bbox_edit_target};
use super::layout::{
    clamp_to_image, image_point_to_screen, screen_to_image, screen_to_image_plane,
};
use super::overlay::AnnotationOverlay;
use crate::AnnotationTool;
use crate::app::SharedImageLayout;
use crate::app::label_commands::{FALLBACK_LABEL_NAME, drawing_label};
use crate::app::tools::{BboxEditMode, cursor_for_edit_mode, cursor_for_resize_handle};
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point,
    ScrollEvent, TouchPhase, Window,
};
use gpui_component::WindowExt as _;
use gpui_component::notification::Notification;
use notatus_core::{AnnotationId, AssetRecord, BoundingBox};

pub(super) fn attach_canvas_interactions(
    canvas: gpui::Stateful<gpui::Div>,
    active_tool: AnnotationTool,
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
    annotations: Vec<AnnotationOverlay>,
) -> gpui::Stateful<gpui::Div> {
    let scroll_view = view.clone();
    let pinch_view = view.clone();
    let canvas = attach_pan(canvas, view.clone());
    let canvas = attach_pointer_tracking(canvas, view.clone(), shared_image_layout.clone());
    canvas
        .when(matches!(active_tool, AnnotationTool::DrawBox), |canvas| {
            attach_draw_box_interactions(
                canvas,
                view.clone(),
                shared_image_layout.clone(),
                annotations.clone(),
            )
        })
        .when(
            matches!(active_tool, AnnotationTool::DrawPolygon),
            |canvas| {
                attach_draw_polygon_interactions(canvas, view.clone(), shared_image_layout.clone())
            },
        )
        .when(matches!(active_tool, AnnotationTool::Select), |canvas| {
            attach_select_interactions(
                canvas,
                view.clone(),
                shared_image_layout.clone(),
                annotations.clone(),
            )
        })
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            scroll_canvas(&scroll_view, event, window, cx);
        })
        .on_pinch(move |event: &PinchEvent, _, cx| pinch_canvas(&pinch_view, event, cx))
}

/// The box tool doubles as the select tool: pressing on a shape selects it
/// and drags or resizes it, pressing on empty image draws a new box, and
/// holding alt always draws so boxes can start inside other boxes.
fn attach_draw_box_interactions(
    canvas: gpui::Stateful<gpui::Div>,
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
    annotations: Vec<AnnotationOverlay>,
) -> gpui::Stateful<gpui::Div> {
    let view_down = view.clone();
    let view_move = view.clone();
    let layout_down = shared_image_layout.clone();
    let layout_move = shared_image_layout.clone();
    let annotations_down = annotations.clone();
    let annotations_move = annotations;
    let up_inside = release_handler(
        view.clone(),
        shared_image_layout.clone(),
        finish_box_gesture,
    );
    let up_outside = release_handler(view, shared_image_layout, finish_box_gesture);

    canvas
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    let _ = view_down.update(cx, |notatus, cx| {
                        notatus.fit_canvas_to_view(cx);
                    });
                    return;
                }

                let layout = layout_down.borrow();
                if let Some(layout) = *layout {
                    let _ = view_down.update(cx, |notatus, cx| {
                        let Some(asset) = notatus.selected_asset() else {
                            return;
                        };
                        let image_pos =
                            screen_to_image_plane(layout.image_bounds, event.position, asset);
                        let drawn_from = clamp_to_image(image_pos, asset);
                        let target = (!event.modifiers.alt)
                            .then(|| {
                                hit_test_bbox_edit_target(
                                    &annotations_down,
                                    image_pos,
                                    layout.image_bounds,
                                    asset,
                                )
                            })
                            .flatten();
                        match target {
                            Some(target) => begin_annotation_edit(
                                notatus,
                                target,
                                &annotations_down,
                                image_pos,
                                cx,
                            ),
                            None => {
                                if notatus.state.selected_annotation().is_some() {
                                    notatus.select_annotation(None, cx);
                                }
                                notatus.tools.begin_draw_box(drawn_from);
                            }
                        }
                        cx.notify();
                    });
                }
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
            let layout = layout_move.borrow();
            if let Some(layout) = *layout {
                let _ = view_move.update(cx, |notatus, cx| {
                    let Some(asset) = notatus.selected_asset().cloned() else {
                        return;
                    };
                    let image_pos =
                        screen_to_image_plane(layout.image_bounds, event.position, &asset);
                    if notatus.tools.draw_box.is_some() {
                        notatus
                            .tools
                            .update_draw_box(clamp_to_image(image_pos, &asset));
                        cx.notify();
                    } else if let Some((annotation_id, bbox)) =
                        notatus.tools.update_bbox_edit(image_pos, &asset)
                    {
                        notatus.update_annotation_bbox(annotation_id, bbox, cx);
                    } else if notatus.tools.bbox_edit.is_none() && notatus.tools.pan.is_none() {
                        let cursor = if event.modifiers.alt {
                            gpui::CursorStyle::Crosshair
                        } else {
                            hover_cursor(
                                &annotations_move,
                                image_pos,
                                layout.image_bounds,
                                &asset,
                                gpui::CursorStyle::Crosshair,
                            )
                        };
                        notatus.set_canvas_cursor(Some(cursor), cx);
                    }
                });
            }
        })
        .on_mouse_up(gpui::MouseButton::Left, up_inside)
        .on_mouse_up_out(gpui::MouseButton::Left, up_outside)
}

/// Ends a gesture given the release point in image coordinates, which may be
/// past the image's edges, if there is a laid-out image.
type FinishGesture = fn(&mut NotatusWindow, Option<(f64, f64)>, &mut Context<NotatusWindow>);

/// A release listener that finishes the current gesture at the release
/// point. Registered for releases both on and off the canvas: once the
/// pointer leaves the canvas it stops reporting moves, so the release is
/// the only place a gesture dragged past the edge can end.
fn release_handler(
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
    finish: FinishGesture,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
    move |event, _, cx| {
        let layout = *shared_image_layout.borrow();
        let _ = view.update(cx, |notatus, cx| {
            let image_pos = layout.zip(notatus.selected_asset()).map(|(layout, asset)| {
                screen_to_image_plane(layout.image_bounds, event.position, asset)
            });
            finish(notatus, image_pos, cx);
        });
    }
}

/// Ends a box-tool gesture: commits the box being drawn, or ends a move or
/// resize. `image_pos` is where the button was released.
fn finish_box_gesture(
    notatus: &mut NotatusWindow,
    image_pos: Option<(f64, f64)>,
    cx: &mut Context<NotatusWindow>,
) {
    if notatus.tools.bbox_edit.is_some() {
        finish_bbox_edit(notatus, image_pos, cx);
        return;
    }
    if notatus.tools.draw_box.is_none() {
        return;
    }
    if let Some((image_pos, asset)) = image_pos.zip(notatus.selected_asset()) {
        let image_pos = clamp_to_image(image_pos, asset);
        notatus.tools.update_draw_box(image_pos);
    }
    if let Some(completion) = notatus.tools.finish_draw_box(min_box_extent(notatus))
        && let Some(bbox) = completion.bbox
        && let Some(asset_id) = notatus.state.selected_asset()
    {
        let result = notatus.state.batch("Draw box", |state| {
            let (label_id, created) = drawing_label(state);
            state
                .add_human_bbox(asset_id, label_id, bbox, None)
                .map(|_| created)
        });
        notatus.status_message = Some(match result {
            Ok(true) => format!(
                "Created annotation with new label \"{}\"",
                FALLBACK_LABEL_NAME
            ),
            Ok(false) => "Created annotation".into(),
            Err(error) => error.to_string(),
        });
    }
    cx.notify();
}

/// How far the pointer goes, in screen pixels, before a press is a drag.
/// Anything shorter is a click with a little hand movement: it draws no box
/// and changes none.
const DRAG_SCREEN_PX: f64 = 4.0;

/// The smallest box a drag draws, in image pixels at the current zoom, and
/// never below one image pixel.
fn min_box_extent(notatus: &NotatusWindow) -> f64 {
    drag_distance(notatus).max(1.0)
}

/// [`DRAG_SCREEN_PX`] in image pixels at the current zoom.
fn drag_distance(notatus: &NotatusWindow) -> f64 {
    let layout = *notatus.canvas_image_layout.borrow();
    layout
        .zip(notatus.selected_asset())
        .map(|(layout, asset)| {
            let shown_width = f64::from(f32::from(layout.image_bounds.size.width));
            f64::from(asset.dimensions.width) / shown_width.max(1.0)
        })
        .map_or(1.0, |image_px_per_screen_px| {
            DRAG_SCREEN_PX * image_px_per_screen_px
        })
}

/// Ends a select-tool gesture: a move, resize, or pan.
fn finish_select_gesture(
    notatus: &mut NotatusWindow,
    image_pos: Option<(f64, f64)>,
    cx: &mut Context<NotatusWindow>,
) {
    if notatus.tools.bbox_edit.is_some() {
        finish_bbox_edit(notatus, image_pos, cx);
    } else if notatus.tools.pan.is_some() {
        notatus.tools.cancel_interactions();
        notatus.set_canvas_cursor(None, cx);
        cx.notify();
    }
}

/// Applies the release point to the box being moved or resized, then ends
/// the edit so the next one starts a new undo step.
fn finish_bbox_edit(
    notatus: &mut NotatusWindow,
    image_pos: Option<(f64, f64)>,
    cx: &mut Context<NotatusWindow>,
) {
    if let Some(image_pos) = image_pos
        && let Some(asset) = notatus.selected_asset().cloned()
        && let Some((annotation_id, bbox)) = notatus.tools.update_bbox_edit(image_pos, &asset)
    {
        notatus.update_annotation_bbox(annotation_id, bbox, cx);
    }
    notatus.tools.cancel_interactions();
    notatus.state.break_history_coalescing();
    notatus.set_canvas_cursor(None, cx);
    cx.notify();
}

fn attach_draw_polygon_interactions(
    canvas: gpui::Stateful<gpui::Div>,
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
) -> gpui::Stateful<gpui::Div> {
    let view_down = view.clone();
    let view_move = view;
    let layout_down = shared_image_layout.clone();
    let layout_move = shared_image_layout;

    canvas
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let Some(layout) = *layout_down.borrow() else {
                    return;
                };
                let _ = view_down.update(cx, |notatus, cx| {
                    let Some(asset) = notatus.selected_asset().cloned() else {
                        return;
                    };
                    let closing = notatus.closes_polygon(event.position, layout.image_bounds);
                    if event.click_count >= 2 {
                        match notatus.tools.polygon_point_count() {
                            // The click that closed the shape was the first
                            // half of this double-click.
                            0 if notatus.tools.polygon_closed_by_click => {}
                            0 | 1 => notatus.fit_canvas_to_view(cx),
                            2 => {}
                            _ => notatus.finish_polygon(window, cx),
                        }
                    } else if closing {
                        notatus.finish_polygon(window, cx);
                    } else {
                        let image_pos =
                            screen_to_image(layout.image_bounds, event.position, &asset);
                        notatus.move_polygon_tool();
                        notatus.tools.add_polygon_point(image_pos);
                    }
                    notatus.tools.polygon_closed_by_click = closing;
                    cx.notify();
                });
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
            let Some(layout) = *layout_move.borrow() else {
                return;
            };
            let _ = view_move.update(cx, |notatus, cx| {
                let closing = notatus.closes_polygon(event.position, layout.image_bounds);
                let Some(asset) = notatus.selected_asset().cloned() else {
                    return;
                };
                let Some(drawing) = &notatus.tools.draw_polygon else {
                    notatus.set_canvas_cursor(None, cx);
                    return;
                };
                // Over the first point, the outline snaps shut to show what
                // a click does there.
                let image_pos = match drawing.points.first() {
                    Some(first) if closing => *first,
                    _ => screen_to_image(layout.image_bounds, event.position, &asset),
                };
                notatus.tools.update_polygon_cursor(image_pos);
                notatus.set_canvas_cursor(closing.then_some(gpui::CursorStyle::PointingHand), cx);
                cx.notify();
            });
        })
}

/// Points a polygon needs before it can close.
const MIN_POLYGON_POINTS: usize = 3;

/// How near the first point, in screen pixels, a click closes the polygon.
const CLOSE_POLYGON_SCREEN_PX: f64 = 8.0;

fn attach_select_interactions(
    canvas: gpui::Stateful<gpui::Div>,
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
    annotations: Vec<AnnotationOverlay>,
) -> gpui::Stateful<gpui::Div> {
    let view_down = view.clone();
    let view_move = view.clone();
    let layout_down = shared_image_layout.clone();
    let layout_move = shared_image_layout.clone();
    let annotations_down = annotations.clone();
    let annotations_move = annotations;
    let up_inside = release_handler(
        view.clone(),
        shared_image_layout.clone(),
        finish_select_gesture,
    );
    let up_outside = release_handler(view, shared_image_layout, finish_select_gesture);

    canvas
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    let _ = view_down.update(cx, |notatus, cx| {
                        notatus.fit_canvas_to_view(cx);
                    });
                    return;
                }

                let layout = layout_down.borrow();
                if let Some(layout) = *layout {
                    let _ = view_down.update(cx, |notatus, cx| {
                        if let Some(asset) = notatus.selected_asset() {
                            let image_pos =
                                screen_to_image_plane(layout.image_bounds, event.position, asset);
                            let hit_target = hit_test_bbox_edit_target(
                                &annotations_down,
                                image_pos,
                                layout.image_bounds,
                                asset,
                            );
                            match hit_target {
                                Some(target) => begin_annotation_edit(
                                    notatus,
                                    target,
                                    &annotations_down,
                                    image_pos,
                                    cx,
                                ),
                                None => {
                                    notatus.select_annotation(None, cx);
                                    notatus
                                        .set_canvas_cursor(Some(gpui::CursorStyle::ClosedHand), cx);
                                    notatus.tools.begin_pan(event.position);
                                }
                            }
                            cx.notify();
                        }
                    });
                }
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
            let layout = layout_move.borrow();
            if let Some(layout) = *layout {
                let _ = view_move.update(cx, |notatus, cx| {
                    let Some(asset) = notatus.selected_asset().cloned() else {
                        return;
                    };
                    let image_pos =
                        screen_to_image_plane(layout.image_bounds, event.position, &asset);
                    if let Some((annotation_id, bbox)) =
                        notatus.tools.update_bbox_edit(image_pos, &asset)
                    {
                        let cursor = notatus.tools.bbox_edit.map(|edit| edit.cursor_style());
                        notatus.set_canvas_cursor(cursor, cx);
                        notatus.update_annotation_bbox(annotation_id, bbox, cx);
                    } else if notatus.tools.pan.is_some() {
                        notatus.tools.update_pan(event.position);
                        cx.notify();
                    } else {
                        let cursor = hover_cursor(
                            &annotations_move,
                            image_pos,
                            layout.image_bounds,
                            &asset,
                            gpui::CursorStyle::OpenHand,
                        );
                        notatus.set_canvas_cursor(Some(cursor), cx);
                    }
                });
            }
        })
        .on_mouse_up(gpui::MouseButton::Left, up_inside)
        .on_mouse_up_out(gpui::MouseButton::Left, up_outside)
}

fn bbox_for_annotation(
    annotations: &[AnnotationOverlay],
    annotation_id: AnnotationId,
) -> Option<BoundingBox> {
    annotations.iter().find_map(|annotation| {
        (annotation.id == annotation_id)
            .then(|| annotation.geometry.as_bbox())
            .flatten()
    })
}

/// Selects the annotation under the pointer and, for boxes, starts moving or
/// resizing it.
fn begin_annotation_edit(
    notatus: &mut NotatusWindow,
    target: BboxHitTarget,
    annotations: &[AnnotationOverlay],
    image_pos: (f64, f64),
    cx: &mut Context<NotatusWindow>,
) {
    let (annotation_id, mode) = match target {
        BboxHitTarget::Handle(id, handle) => (id, BboxEditMode::Resize(handle)),
        BboxHitTarget::Body(id) => (id, BboxEditMode::Move),
    };
    notatus.select_annotation(Some(annotation_id), cx);
    match bbox_for_annotation(annotations, annotation_id) {
        Some(bbox) => {
            let distance = drag_distance(notatus);
            notatus
                .tools
                .begin_bbox_edit(annotation_id, mode, bbox, image_pos, distance);
            notatus.set_canvas_cursor(Some(cursor_for_edit_mode(mode)), cx);
        }
        // Polygons can be selected but not dragged yet.
        None => notatus.set_canvas_cursor(Some(gpui::CursorStyle::PointingHand), cx),
    }
}

/// Cursor for hovering: resize arrows on handles, a move hand over shapes,
/// and `idle` elsewhere.
fn hover_cursor(
    annotations: &[AnnotationOverlay],
    image_pos: (f64, f64),
    image_bounds: Bounds<Pixels>,
    asset: &AssetRecord,
    idle: gpui::CursorStyle,
) -> gpui::CursorStyle {
    match hit_test_bbox_edit_target(annotations, image_pos, image_bounds, asset) {
        Some(BboxHitTarget::Handle(_, handle)) => cursor_for_resize_handle(handle),
        Some(BboxHitTarget::Body(_)) => gpui::CursorStyle::OpenHand,
        None => idle,
    }
}

/// Records the pointer's image position while the crosshair is shown.
fn attach_pointer_tracking(
    canvas: gpui::Stateful<gpui::Div>,
    view: gpui::WeakEntity<NotatusWindow>,
    shared_image_layout: SharedImageLayout,
) -> gpui::Stateful<gpui::Div> {
    let hover_view = view.clone();
    canvas
        .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
            let Some(layout) = *shared_image_layout.borrow() else {
                return;
            };
            let _ = view.update(cx, |notatus, cx| {
                if !notatus.view_options.crosshair {
                    return;
                }
                if let Some(asset) = notatus.selected_asset() {
                    let pos = screen_to_image(layout.image_bounds, event.position, asset);
                    notatus.tools.pointer_image_pos = Some(pos);
                    cx.notify();
                }
            });
        })
        .on_hover(move |hovered, _, cx| {
            if !hovered {
                let _ = hover_view.update(cx, |notatus, cx| {
                    if notatus.tools.pointer_image_pos.take().is_some() {
                        cx.notify();
                    }
                });
            }
        })
}

/// Dragging with the middle button, or with the left while Space is held,
/// pans the view in every tool.
fn attach_pan(
    canvas: gpui::Stateful<gpui::Div>,
    view: gpui::WeakEntity<NotatusWindow>,
) -> gpui::Stateful<gpui::Div> {
    let view_down = view.clone();
    let view_move = view.clone();
    let view_up = view;
    canvas
        // Captured, so a press that pans never reaches the active tool.
        .capture_any_mouse_down(move |event: &MouseDownEvent, _, cx| {
            let _ = view_down.update(cx, |notatus, cx| {
                let pans = match event.button {
                    gpui::MouseButton::Middle => true,
                    gpui::MouseButton::Left => notatus.tools.space_held,
                    _ => false,
                };
                if pans {
                    notatus.tools.begin_pan(event.position);
                    notatus.set_canvas_cursor(Some(gpui::CursorStyle::ClosedHand), cx);
                    cx.stop_propagation();
                }
            });
        })
        .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
            if event.pressed_button.is_none() {
                return;
            }
            let _ = view_move.update(cx, |notatus, cx| {
                if notatus.tools.pan.is_some() {
                    notatus.tools.update_pan(event.position);
                    cx.notify();
                }
            });
        })
        .on_mouse_up(gpui::MouseButton::Middle, end_pan(view_up.clone()))
        .on_mouse_up_out(gpui::MouseButton::Middle, end_pan(view_up.clone()))
        .on_mouse_up(gpui::MouseButton::Left, end_pan(view_up.clone()))
        .on_mouse_up_out(gpui::MouseButton::Left, end_pan(view_up))
}

fn end_pan(
    view: gpui::WeakEntity<NotatusWindow>,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        let _ = view.update(cx, |notatus, cx| {
            if notatus.tools.pan.take().is_some() {
                notatus.set_canvas_cursor(None, cx);
            }
        });
    }
}

/// A mouse wheel zooms. Two fingers on a trackpad pan, as they scroll
/// everywhere else, and zoom with Ctrl held (Cmd on macOS).
fn scroll_canvas(
    view: &gpui::WeakEntity<NotatusWindow>,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let delta = event.delta.pixel_delta(window.line_height());
    let dy = f32::from(delta.y);
    // Only trackpads report exact pixels; wheels report lines.
    let trackpad = event.delta.precise();
    let _ = view.update(cx, |notatus, cx| {
        if trackpad && !event.modifiers.secondary(cx) {
            notatus.tools.viewport.pan_x += f32::from(delta.x);
            notatus.tools.viewport.pan_y += dy;
            cx.notify();
        } else if dy != 0.0 {
            // Up, which scrolls towards earlier content, brings the image
            // closer. A wheel zooms by a fixed step, a trackpad by distance.
            let factor = match trackpad {
                true => (dy * TRACKPAD_ZOOM_PER_PX).exp(),
                false if dy > 0.0 => 1.1,
                false => 1.0 / 1.1,
            };
            notatus.zoom_canvas_at(event.position, factor, cx);
        }
    });
}

/// How fast two fingers zoom: about 1.6 times for every 100 pixels.
const TRACKPAD_ZOOM_PER_PX: f32 = 0.005;

/// Scales the image with the distance between two fingers.
fn pinch_canvas(view: &gpui::WeakEntity<NotatusWindow>, event: &PinchEvent, cx: &mut App) {
    let _ = view.update(cx, |notatus, cx| {
        if event.phase == TouchPhase::Started {
            notatus.tools.pinch_scale = None;
        }
        // Each event adds to the scale the gesture started from.
        let before = notatus.tools.pinch_scale.unwrap_or(1.0);
        let scale = (before + event.delta).max(0.05);
        notatus.tools.pinch_scale = Some(scale);
        if scale != before {
            notatus.zoom_canvas_at(event.position, scale / before, cx);
        }
    });
}

impl NotatusWindow {
    /// Zooms by `factor`, keeping what is under `position` in place.
    pub(in crate::app) fn zoom_canvas_at(
        &mut self,
        position: Point<Pixels>,
        factor: f32,
        cx: &mut Context<Self>,
    ) {
        let layout = *self.canvas_image_layout.borrow();
        match layout {
            Some(layout) => self
                .tools
                .viewport
                .zoom_at(position, layout.fit_bounds, factor),
            None => self.tools.viewport.zoom_by(factor),
        }
        cx.notify();
    }

    /// Space makes the left button pan while it is held. Not in the middle
    /// of a drag, which keeps the meaning it started with.
    pub(in crate::app) fn hold_space(&mut self, cx: &mut Context<Self>) {
        let dragging = self.tools.draw_box.is_some() || self.tools.bbox_edit.is_some();
        if !dragging && !self.tools.space_held {
            self.tools.space_held = true;
            cx.notify();
        }
    }

    pub(in crate::app) fn release_space(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tools.space_held) {
            cx.notify();
        }
    }

    /// Whether a click at `position` lands on the first point of a polygon
    /// that has enough points to close.
    fn closes_polygon(&self, position: Point<Pixels>, image_bounds: Bounds<Pixels>) -> bool {
        let (Some(drawing), Some(asset)) = (&self.tools.draw_polygon, self.selected_asset()) else {
            return false;
        };
        if drawing.points.len() < MIN_POLYGON_POINTS {
            return false;
        }
        let (x, y) = drawing.points[0];
        let first = image_point_to_screen(
            image_bounds,
            f64::from(asset.dimensions.width),
            f64::from(asset.dimensions.height),
            x,
            y,
        );
        (position - first).magnitude() <= CLOSE_POLYGON_SCREEN_PX
    }

    /// Turns the points placed so far into a polygon annotation. With too few
    /// for a shape, says so and leaves them to be added to.
    pub(in crate::app) fn finish_polygon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asset_id) = self.state.selected_asset() else {
            return;
        };
        if self.tools.polygon_point_count() < MIN_POLYGON_POINTS {
            self.status_message = Some("A polygon needs at least three points".to_string());
            cx.notify();
            return;
        }
        let result = match self.tools.finish_polygon() {
            // A label made on the fly undoes with its shape.
            Some(polygon) => self
                .state
                .batch("Draw polygon", |state| {
                    let (label_id, _) = drawing_label(state);
                    state.add_human_polygon(asset_id, label_id, polygon, None)
                })
                .map_err(|error| error.to_string()),
            None => Err("Polygon needs at least three valid points".to_string()),
        };
        self.canvas_cursor = None;
        self.status_message = Some(match result {
            Ok(_) => "Created segmentation polygon".to_string(),
            Err(message) => {
                window.push_notification(
                    Notification::warning(message.clone()).title("Invalid polygon"),
                    cx,
                );
                message
            }
        });
        cx.notify();
    }

    pub(in crate::app) fn set_canvas_cursor(
        &mut self,
        cursor: Option<gpui::CursorStyle>,
        cx: &mut Context<Self>,
    ) {
        if self.canvas_cursor != cursor {
            self.canvas_cursor = cursor;
            cx.notify();
        }
    }
}
