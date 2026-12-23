use crate::{AnnotationTool, UiState};
use gpui::{Bounds, Pixels, Point};
use notatus_core::{AnnotationId, AssetId, AssetRecord, BoundingBox, Polygon};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct DrawingState {
    pub(in crate::app) start_image_pos: (f64, f64),
    pub(in crate::app) current_image_pos: (f64, f64),
}

#[derive(Clone, Debug, Default)]
pub(in crate::app) struct PolygonDrawingState {
    pub(in crate::app) points: Vec<(f64, f64)>,
    /// Points taken back, the latest last, until another is placed.
    undone: Vec<(f64, f64)>,
    pub(in crate::app) current_image_pos: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct CanvasViewport {
    pub(in crate::app) zoom: f32,
    pub(in crate::app) pan_x: f32,
    pub(in crate::app) pan_y: f32,
}

impl Default for CanvasViewport {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

impl CanvasViewport {
    const MIN_ZOOM: f32 = 0.25;
    /// Relative to fit-to-view. High enough that a 4000 pixel image shrunk
    /// to fit can be zoomed to several screen pixels per image pixel, for
    /// placing box edges exactly.
    const MAX_ZOOM: f32 = 32.0;

    pub(in crate::app) fn reset(&mut self) {
        *self = Self::default();
    }

    /// The limits make room for where the zoom already is: showing a small or
    /// huge image at its own size can put it outside them, and stepping from
    /// there must not jump.
    pub(in crate::app) fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor)
            .clamp(Self::MIN_ZOOM.min(self.zoom), Self::MAX_ZOOM.max(self.zoom));
    }

    pub(in crate::app) fn zoom_at(
        &mut self,
        screen_pos: Point<Pixels>,
        fit_bounds: Bounds<Pixels>,
        factor: f32,
    ) {
        let mut stepped = *self;
        stepped.zoom_by(factor);
        self.set_zoom_at(screen_pos, fit_bounds, stepped.zoom);
    }

    /// Sets the zoom, keeping what is under `screen_pos` in place.
    pub(in crate::app) fn set_zoom_at(
        &mut self,
        screen_pos: Point<Pixels>,
        fit_bounds: Bounds<Pixels>,
        zoom: f32,
    ) {
        let old_zoom = self.zoom;
        self.zoom = zoom;
        let zoom_ratio = self.zoom / old_zoom;
        if (zoom_ratio - 1.0).abs() < f32::EPSILON {
            return;
        }

        let fit_x: f32 = fit_bounds.origin.x.into();
        let fit_y: f32 = fit_bounds.origin.y.into();
        let fit_w: f32 = fit_bounds.size.width.into();
        let fit_h: f32 = fit_bounds.size.height.into();
        let cursor_x: f32 = screen_pos.x.into();
        let cursor_y: f32 = screen_pos.y.into();

        let old_w = fit_w * old_zoom;
        let old_h = fit_h * old_zoom;
        let old_origin_x = fit_x + self.pan_x - (old_w - fit_w) / 2.0;
        let old_origin_y = fit_y + self.pan_y - (old_h - fit_h) / 2.0;
        let old_rel_x = cursor_x - old_origin_x;
        let old_rel_y = cursor_y - old_origin_y;

        let new_w = fit_w * self.zoom;
        let new_h = fit_h * self.zoom;
        let new_origin_x = cursor_x - old_rel_x * zoom_ratio;
        let new_origin_y = cursor_y - old_rel_y * zoom_ratio;

        self.pan_x = new_origin_x - fit_x + (new_w - fit_w) / 2.0;
        self.pan_y = new_origin_y - fit_y + (new_h - fit_h) / 2.0;
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct PanState {
    start_screen_pos: Point<Pixels>,
    start_pan_x: f32,
    start_pan_y: f32,
}

#[derive(Clone, Debug, Default)]
pub(in crate::app) struct ToolInteractionState {
    pub(in crate::app) draw_box: Option<DrawingState>,
    /// The polygon being drawn, while the polygon tool is on its image.
    pub(in crate::app) draw_polygon: Option<PolygonDrawingState>,
    /// The image the polygon tool is on.
    polygon_media: Option<AssetId>,
    /// Polygons left half drawn, by image, until the tool is back on them.
    kept_polygons: HashMap<AssetId, PolygonDrawingState>,
    /// The last click closed a polygon on its first point.
    pub(in crate::app) polygon_closed_by_click: bool,
    pub(in crate::app) bbox_edit: Option<super::BboxEditState>,
    pub(in crate::app) pan: Option<PanState>,
    /// Space is down, so the left button pans instead of using the tool.
    pub(in crate::app) space_held: bool,
    pub(in crate::app) viewport: CanvasViewport,
    /// How far the current pinch has scaled the image.
    pub(in crate::app) pinch_scale: Option<f32>,
    /// Pointer position in image space, tracked for the crosshair.
    pub(in crate::app) pointer_image_pos: Option<(f64, f64)>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct DrawBoxCompletion {
    pub(in crate::app) bbox: Option<BoundingBox>,
}

impl ToolInteractionState {
    /// Shows the whole image, leaving any shape being drawn alone.
    pub(in crate::app) fn fit_canvas_to_view(&mut self) {
        self.pan = None;
        self.viewport.reset();
    }

    /// Starts over for another image.
    pub(in crate::app) fn change_media(&mut self) {
        self.draw_box = None;
        self.cancel_interactions();
        self.viewport.reset();
    }

    /// Puts the polygon tool on `media`, or away with `None`. A polygon half
    /// drawn where it was is kept, and one left on `media` goes on.
    ///
    /// Returns whether a polygon was put aside.
    pub(in crate::app) fn move_polygon_tool(&mut self, media: Option<AssetId>) -> bool {
        if media == self.polygon_media {
            return false;
        }
        let from = std::mem::replace(&mut self.polygon_media, media);
        let left = self.draw_polygon.take();
        self.draw_polygon = media.and_then(|media| self.kept_polygons.remove(&media));
        let Some((from, mut polygon)) = from.zip(left) else {
            return false;
        };
        polygon.current_image_pos = None;
        self.kept_polygons.insert(from, polygon);
        true
    }

    /// The polygon left half drawn on `media`, if there is one.
    pub(in crate::app) fn kept_polygon(&self, media: AssetId) -> Option<&PolygonDrawingState> {
        self.kept_polygons.get(&media)
    }

    pub(in crate::app) fn clear_for_tool(&mut self, tool: AnnotationTool) {
        if !matches!(tool, AnnotationTool::DrawBox) {
            self.draw_box = None;
        }
        if !matches!(tool, AnnotationTool::Select) {
            self.bbox_edit = None;
            self.pan = None;
        }
    }

    pub(in crate::app) fn cancel_interactions(&mut self) {
        self.bbox_edit = None;
        self.pan = None;
    }

    /// Drops any box or polygon being drawn.
    pub(in crate::app) fn cancel_drawing(&mut self) {
        self.draw_box = None;
        self.draw_polygon = None;
        self.cancel_interactions();
    }

    /// Removes the most recent polygon vertex, abandoning the polygon when
    /// none remain.
    pub(in crate::app) fn undo_polygon_point(&mut self) {
        if let Some(polygon) = &mut self.draw_polygon {
            polygon.undone.extend(polygon.points.pop());
            if polygon.points.is_empty() {
                self.draw_polygon = None;
            }
        }
    }

    /// Puts back the last point taken back, if there is one.
    pub(in crate::app) fn redo_polygon_point(&mut self) -> bool {
        let Some(polygon) = &mut self.draw_polygon else {
            return false;
        };
        let point = polygon.undone.pop();
        polygon.points.extend(point);
        point.is_some()
    }

    pub(in crate::app) fn can_redo_polygon_point(&self) -> bool {
        self.draw_polygon
            .as_ref()
            .is_some_and(|polygon| !polygon.undone.is_empty())
    }

    pub(in crate::app) fn begin_draw_box(&mut self, image_pos: (f64, f64)) {
        self.draw_box = Some(DrawingState {
            start_image_pos: image_pos,
            current_image_pos: image_pos,
        });
    }

    pub(in crate::app) fn update_draw_box(&mut self, image_pos: (f64, f64)) {
        if let Some(ref mut drawing) = self.draw_box {
            drawing.current_image_pos = image_pos;
        }
    }

    /// Ends the drawing. Boxes narrower or shorter than `min_extent` image
    /// pixels are dropped, as they come from clicks rather than drags.
    pub(in crate::app) fn finish_draw_box(&mut self, min_extent: f64) -> Option<DrawBoxCompletion> {
        let drawing = self.draw_box.take()?;
        let (x1, y1) = drawing.start_image_pos;
        let (x2, y2) = drawing.current_image_pos;
        let min_x = x1.min(x2);
        let min_y = y1.min(y2);
        let w = (x2 - x1).abs();
        let h = (y2 - y1).abs();
        let bbox = if w >= min_extent && h >= min_extent {
            BoundingBox::from_xywh(min_x, min_y, w, h).ok()
        } else {
            None
        };

        Some(DrawBoxCompletion { bbox })
    }

    pub(in crate::app) fn add_polygon_point(&mut self, image_pos: (f64, f64)) {
        let drawing = self.draw_polygon.get_or_insert_with(Default::default);
        drawing.points.push(image_pos);
        drawing.undone.clear();
        drawing.current_image_pos = Some(image_pos);
    }

    pub(in crate::app) fn update_polygon_cursor(&mut self, image_pos: (f64, f64)) {
        if let Some(drawing) = &mut self.draw_polygon {
            drawing.current_image_pos = Some(image_pos);
        }
    }

    pub(in crate::app) fn polygon_point_count(&self) -> usize {
        self.draw_polygon
            .as_ref()
            .map(|drawing| drawing.points.len())
            .unwrap_or_default()
    }

    pub(in crate::app) fn finish_polygon(&mut self) -> Option<Polygon> {
        let drawing = self.draw_polygon.take()?;
        UiState::polygon_from_points(&drawing.points).ok()
    }

    pub(in crate::app) fn begin_bbox_edit(
        &mut self,
        annotation_id: AnnotationId,
        mode: super::BboxEditMode,
        start_bbox: BoundingBox,
        start_image_pos: (f64, f64),
        drag_distance: f64,
    ) {
        self.bbox_edit = Some(super::BboxEditState::new(
            annotation_id,
            mode,
            start_bbox,
            start_image_pos,
            drag_distance,
        ));
    }

    /// The box as the pointer has dragged it, or `None` while the press is
    /// still a click.
    pub(in crate::app) fn update_bbox_edit(
        &mut self,
        image_pos: (f64, f64),
        asset: &AssetRecord,
    ) -> Option<(AnnotationId, BoundingBox)> {
        let edit = self.bbox_edit.as_mut()?;
        edit.track(image_pos);
        let edit = *edit;
        edit.updated_bbox(image_pos, asset)
            .map(|bbox| (edit.annotation_id, bbox))
    }

    pub(in crate::app) fn begin_pan(&mut self, screen_pos: Point<Pixels>) {
        self.pan = Some(PanState {
            start_screen_pos: screen_pos,
            start_pan_x: self.viewport.pan_x,
            start_pan_y: self.viewport.pan_y,
        });
    }

    pub(in crate::app) fn update_pan(&mut self, screen_pos: Point<Pixels>) {
        let Some(pan) = self.pan else {
            return;
        };
        let dx: f32 = (screen_pos.x - pan.start_screen_pos.x).into();
        let dy: f32 = (screen_pos.y - pan.start_screen_pos.y).into();
        self.viewport.pan_x = pan.start_pan_x + dx;
        self.viewport.pan_y = pan.start_pan_y + dy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[test]
    fn finishing_draw_box_returns_bbox_for_large_drag() {
        let mut tools = ToolInteractionState::default();

        tools.begin_draw_box((30.0, 40.0));
        tools.update_draw_box((10.0, 20.0));
        let completion = tools.finish_draw_box(1.0).unwrap();

        assert_eq!(
            completion.bbox,
            Some(BoundingBox::from_xywh(10.0, 20.0, 20.0, 20.0).unwrap())
        );
        assert!(tools.draw_box.is_none());
    }

    #[test]
    fn finishing_draw_box_ignores_tiny_drag() {
        let mut tools = ToolInteractionState::default();

        tools.begin_draw_box((10.0, 10.0));
        tools.update_draw_box((10.5, 12.0));
        let completion = tools.finish_draw_box(1.0).unwrap();

        assert_eq!(completion.bbox, None);
    }

    #[test]
    fn finishing_draw_box_uses_the_given_minimum() {
        let mut tools = ToolInteractionState::default();

        tools.begin_draw_box((10.0, 10.0));
        tools.update_draw_box((22.0, 30.0));
        assert_eq!(tools.finish_draw_box(15.0).unwrap().bbox, None);

        tools.begin_draw_box((10.0, 10.0));
        tools.update_draw_box((25.0, 30.0));
        assert!(tools.finish_draw_box(15.0).unwrap().bbox.is_some());
    }

    #[test]
    fn pan_updates_viewport_from_drag_delta() {
        let mut tools = ToolInteractionState::default();

        tools.begin_pan(gpui::point(px(10.0), px(20.0)));
        tools.update_pan(gpui::point(px(25.0), px(5.0)));
        tools.cancel_interactions();

        assert_eq!(tools.viewport.pan_x, 15.0);
        assert_eq!(tools.viewport.pan_y, -15.0);
        assert!(tools.pan.is_none());
    }

    #[test]
    fn zoom_is_clamped() {
        let mut viewport = CanvasViewport::default();

        viewport.zoom_by(100.0);
        assert_eq!(viewport.zoom, CanvasViewport::MAX_ZOOM);

        viewport.zoom_by(0.001);
        assert_eq!(viewport.zoom, CanvasViewport::MIN_ZOOM);
    }

    #[test]
    fn zooming_out_never_enlarges_an_image_already_below_the_minimum() {
        let mut viewport = CanvasViewport::default();
        viewport.set_zoom_at(
            gpui::point(px(0.0), px(0.0)),
            gpui::bounds(gpui::point(px(0.0), px(0.0)), size(px(100.0), px(100.0))),
            0.05,
        );
        assert_eq!(viewport.zoom, 0.05);

        viewport.zoom_by(0.8);
        assert_eq!(viewport.zoom, 0.05);
        viewport.zoom_by(1.25);
        assert_eq!(viewport.zoom, 0.0625);
    }

    #[test]
    fn changing_media_resets_interaction_state() {
        let mut tools = ToolInteractionState::default();
        tools.begin_draw_box((10.0, 10.0));
        tools.begin_bbox_edit(
            AnnotationId::new(),
            crate::app::tools::BboxEditMode::Move,
            BoundingBox::from_xywh(10.0, 10.0, 20.0, 20.0).unwrap(),
            (15.0, 15.0),
            1.0,
        );
        tools.begin_pan(gpui::point(px(10.0), px(20.0)));
        tools.viewport.zoom_by(2.0);

        tools.change_media();

        assert!(tools.draw_box.is_none());
        assert!(tools.bbox_edit.is_none());
        assert!(tools.pan.is_none());
        assert_eq!(tools.viewport.zoom, 1.0);
        assert_eq!(tools.viewport.pan_x, 0.0);
        assert_eq!(tools.viewport.pan_y, 0.0);
    }

    #[test]
    fn finishing_polygon_returns_valid_polygon() {
        let mut tools = ToolInteractionState::default();

        tools.add_polygon_point((10.0, 10.0));
        tools.add_polygon_point((40.0, 10.0));
        tools.add_polygon_point((40.0, 40.0));
        tools.add_polygon_point((10.0, 40.0));

        let polygon = tools.finish_polygon().unwrap();

        assert_eq!(polygon.points.len(), 4);
        assert!(tools.draw_polygon.is_none());
    }

    #[test]
    fn finishing_polygon_ignores_too_few_points() {
        let mut tools = ToolInteractionState::default();

        tools.add_polygon_point((10.0, 10.0));
        tools.add_polygon_point((40.0, 10.0));

        assert_eq!(tools.finish_polygon(), None);
        assert!(tools.draw_polygon.is_none());
    }

    #[test]
    fn zoom_at_adjusts_pan_to_anchor_cursor() {
        let mut viewport = CanvasViewport::default();
        let fit_bounds = gpui::bounds(gpui::point(px(100.0), px(50.0)), size(px(400.0), px(300.0)));

        viewport.zoom_at(gpui::point(px(300.0), px(200.0)), fit_bounds, 2.0);

        assert_eq!(viewport.zoom, 2.0);
        assert_eq!(viewport.pan_x, 0.0);
        assert_eq!(viewport.pan_y, 0.0);

        viewport.zoom_at(gpui::point(px(100.0), px(50.0)), fit_bounds, 2.0);

        assert_eq!(viewport.zoom, 4.0);
        assert_eq!(viewport.pan_x, 200.0);
        assert_eq!(viewport.pan_y, 150.0);
    }

    #[test]
    fn removing_polygon_points_abandons_empty_polygon() {
        let mut tools = ToolInteractionState::default();
        tools.add_polygon_point((1.0, 1.0));
        tools.add_polygon_point((5.0, 1.0));

        tools.undo_polygon_point();
        assert_eq!(tools.polygon_point_count(), 1);

        tools.undo_polygon_point();
        assert!(tools.draw_polygon.is_none());
    }

    #[test]
    fn cancel_interactions_drops_active_pan_and_bbox_edit() {
        let mut tools = ToolInteractionState::default();
        tools.begin_bbox_edit(
            AnnotationId::new(),
            crate::app::tools::BboxEditMode::Move,
            BoundingBox::from_xywh(0.0, 0.0, 10.0, 10.0).unwrap(),
            (5.0, 5.0),
            1.0,
        );
        tools.begin_pan(gpui::point(px(0.0), px(0.0)));

        tools.cancel_interactions();

        assert!(tools.bbox_edit.is_none());
        assert!(tools.pan.is_none());
    }

    #[test]
    fn clear_for_tool_drops_pan_when_switching_away_from_select() {
        let mut tools = ToolInteractionState::default();
        tools.begin_pan(gpui::point(px(0.0), px(0.0)));
        tools.update_pan(gpui::point(px(20.0), px(30.0)));

        tools.clear_for_tool(AnnotationTool::DrawBox);

        assert!(tools.pan.is_none());
        assert_eq!(tools.viewport.pan_x, 20.0);
        assert_eq!(tools.viewport.pan_y, 30.0);
    }

    #[test]
    fn clear_for_tool_preserves_pan_when_staying_on_select() {
        let mut tools = ToolInteractionState::default();
        tools.begin_pan(gpui::point(px(0.0), px(0.0)));
        tools.update_pan(gpui::point(px(20.0), px(30.0)));

        tools.clear_for_tool(AnnotationTool::Select);

        assert!(tools.pan.is_some());
        assert_eq!(tools.viewport.pan_x, 20.0);
        assert_eq!(tools.viewport.pan_y, 30.0);
    }
}
