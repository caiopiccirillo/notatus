//! Editing annotations and image labels: undo and redo, selection,
//! relabeling, resizing, and deleting.

use crate::app::window::NotatusWindow;
use crate::{AnnotationTool, Direction};
use gpui::Context;
use notatus_core::{AnnotationId, AssetId, BoundingBox, ClassificationId, LabelId};

impl NotatusWindow {
    /// Takes back the last step. While a shape is being drawn that is its
    /// last point, or the box under the pointer, and nothing before it.
    pub(super) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.tools.draw_polygon.is_some() {
            self.tools.undo_polygon_point();
            self.status_message = Some("Undid polygon point".to_string());
            cx.notify();
            return;
        }
        if self.tools.draw_box.is_some() {
            self.cancel(cx);
            return;
        }
        self.tools.cancel_interactions();
        self.status_message = Some(match self.state.undo() {
            Some(description) => format!("Undid {}", description.to_lowercase()),
            None => "Nothing to undo".to_string(),
        });
        self.after_history_jump(cx);
    }

    pub(super) fn redo(&mut self, cx: &mut Context<Self>) {
        if self.tools.draw_polygon.is_some() {
            self.status_message = Some(match self.tools.redo_polygon_point() {
                true => "Redid polygon point".to_string(),
                false => "Nothing to redo".to_string(),
            });
            cx.notify();
            return;
        }
        if self.tools.draw_box.is_some() {
            return;
        }
        self.tools.cancel_interactions();
        self.status_message = Some(match self.state.redo() {
            Some(description) => format!("Redid {}", description.to_lowercase()),
            None => "Nothing to redo".to_string(),
        });
        self.after_history_jump(cx);
    }

    /// What undo would take back now, if anything.
    pub(super) fn undo_description(&self) -> Option<&'static str> {
        if self.tools.draw_polygon.is_some() {
            return Some("Polygon point");
        }
        self.state.undo_description()
    }

    /// What redo would put back now, if anything.
    pub(super) fn redo_description(&self) -> Option<&'static str> {
        if self.tools.draw_polygon.is_some() {
            return self
                .tools
                .can_redo_polygon_point()
                .then_some("Polygon point");
        }
        self.state.redo_description()
    }

    /// Follows the active tool and media with the polygon being drawn, and
    /// returns whether a half-drawn one was put aside.
    pub(super) fn move_polygon_tool(&mut self) -> bool {
        let on_polygons = self.state.active_tool() == AnnotationTool::DrawPolygon;
        let media = self.state.selected_asset().filter(|_| on_polygons);
        self.tools.move_polygon_tool(media)
    }

    fn after_history_jump(&mut self, cx: &mut Context<Self>) {
        self.move_polygon_tool();
        self.hovered_annotation = None;
        cx.notify();
    }

    pub(super) fn step_annotation(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if let Some(annotation_id) = self.state.adjacent_annotation(direction) {
            self.select_annotation(Some(annotation_id), cx);
        }
    }

    pub(super) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        if self.tools.draw_polygon.is_some() {
            self.tools.undo_polygon_point();
            cx.notify();
            return;
        }
        let Some(annotation_id) = self.state.selected_annotation() else {
            return;
        };
        self.delete_annotation(annotation_id, cx);
    }

    pub(super) fn delete_annotation(
        &mut self,
        annotation_id: AnnotationId,
        cx: &mut Context<Self>,
    ) {
        match self.state.remove_annotation(annotation_id) {
            Ok(()) => {
                self.hovered_annotation = None;
                self.status_message = Some("Deleted annotation".to_string());
            }
            Err(error) => self.status_message = Some(error.to_string()),
        }
        cx.notify();
    }

    /// Escape: abandon an in-progress shape first, then clear the selection.
    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.tools.draw_box.is_some() || self.tools.draw_polygon.is_some() {
            self.tools.cancel_drawing();
            self.status_message = Some("Cancelled drawing".to_string());
            cx.notify();
        } else if self.state.selected_annotation().is_some() {
            self.select_annotation(None, cx);
        }
    }

    pub(super) fn update_annotation_label(
        &mut self,
        annotation_id: AnnotationId,
        label_id: LabelId,
        cx: &mut Context<Self>,
    ) {
        let result = self.state.update_annotation_label(annotation_id, label_id);
        self.show_result(result, cx);
    }

    pub(super) fn toggle_image_classification(
        &mut self,
        asset_id: AssetId,
        label_id: LabelId,
        cx: &mut Context<Self>,
    ) {
        let result = self.state.toggle_image_classification(asset_id, label_id);
        self.show_result(result, cx);
    }

    pub(super) fn remove_classification(
        &mut self,
        classification_id: ClassificationId,
        cx: &mut Context<Self>,
    ) {
        let result = self.state.remove_classification(classification_id);
        self.show_result(result, cx);
    }

    pub(super) fn update_annotation_bbox(
        &mut self,
        annotation_id: AnnotationId,
        bbox: BoundingBox,
        cx: &mut Context<Self>,
    ) {
        let result = self.state.update_annotation_bbox(annotation_id, bbox);
        self.show_result(result, cx);
    }

    pub(super) fn select_annotation(
        &mut self,
        annotation_id: Option<AnnotationId>,
        cx: &mut Context<Self>,
    ) {
        let result = self.state.select_annotation(annotation_id);
        self.show_result(result, cx);
    }

    pub(super) fn hover_annotation(
        &mut self,
        annotation_id: Option<AnnotationId>,
        cx: &mut Context<Self>,
    ) {
        if self.hovered_annotation != annotation_id {
            self.hovered_annotation = annotation_id;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::support::open_test_window;
    use gpui::TestAppContext;
    use notatus_core::{AnnotationId, LabelId};

    #[gpui::test]
    fn a_change_on_screen_clears_the_message_and_a_failure_explains(cx: &mut TestAppContext) {
        let (_, view) = open_test_window(cx);
        view.update(cx, |notatus, cx| {
            notatus.status_message = Some("Undid create label".to_string());
            notatus.select_annotation(None, cx);
            assert_eq!(notatus.status_message, None);

            notatus.update_annotation_label(AnnotationId::new(), LabelId::new(), cx);
            assert!(notatus.status_message.is_some());
        });
    }
}
