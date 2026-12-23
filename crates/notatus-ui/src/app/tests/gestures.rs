//! Drawing, panning, and zooming on the canvas with the mouse, keyboard, and
//! trackpad.

use super::support::open_test_window;
use crate::app::window::NotatusWindow;
use crate::{AnnotationTool, Direction};
use gpui::{
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, PinchEvent,
    Pixels, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, px,
};
use notatus_core::{AnnotationGeometry, BoundingBox};

struct Canvas {
    cx: VisualTestContext,
    view: gpui::Entity<NotatusWindow>,
}

impl Canvas {
    fn open(cx: &mut TestAppContext, tool: AnnotationTool) -> Self {
        let (window, view) = open_test_window(cx);
        view.update(cx, |notatus, cx| {
            let label = notatus.state.add_label("Person");
            let asset = notatus
                .state
                .add_local_image_asset("/tmp/notatus-gesture.png", 100, 100)
                .unwrap();
            notatus.state.select_asset(asset).unwrap();
            notatus.state.select_label(label).unwrap();
            notatus.set_canvas_tool(tool, cx);
        });
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        Self { cx, view }
    }

    /// The window position of an image coordinate.
    fn screen(&mut self, (x, y): (f64, f64)) -> gpui::Point<Pixels> {
        self.view.update(&mut self.cx, |notatus, _| {
            let bounds = notatus.canvas_image_layout.borrow().unwrap().image_bounds;
            gpui::point(
                bounds.origin.x + bounds.size.width * (x as f32 / 100.0),
                bounds.origin.y + bounds.size.height * (y as f32 / 100.0),
            )
        })
    }

    /// A window position left of the canvas, over the left dock, at the
    /// height of image row `y`.
    fn off_canvas_left(&mut self, y: f64) -> gpui::Point<Pixels> {
        gpui::point(px(4.0), self.screen((0.0, y)).y)
    }

    /// Presses at `from`, moves to `to` on the image, and releases at
    /// `release`, which may be anywhere in the window.
    fn drag_and_release(
        &mut self,
        button: MouseButton,
        from: (f64, f64),
        to: (f64, f64),
        release: gpui::Point<Pixels>,
    ) {
        let none = Modifiers::none();
        let start = self.screen(from);
        let end = self.screen(to);
        self.cx.simulate_mouse_move(start, None, none);
        self.cx.simulate_mouse_down(start, button, none);
        self.cx.simulate_mouse_move(end, button, none);
        self.cx.simulate_mouse_up(release, button, none);
        self.cx.run_until_parked();
    }

    fn boxes(&mut self) -> Vec<BoundingBox> {
        self.view.update(&mut self.cx, |notatus, _| {
            notatus
                .state
                .dataset()
                .annotations
                .iter()
                .filter_map(|annotation| annotation.geometry.as_bbox())
                .collect()
        })
    }
}

#[gpui::test]
fn box_released_off_canvas_is_drawn_to_the_image_edge(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let release = canvas.off_canvas_left(60.0);

    canvas.drag_and_release(MouseButton::Left, (50.0, 50.0), (40.0, 60.0), release);

    let boxes = canvas.boxes();
    assert_eq!(boxes.len(), 1, "the box is created");
    let bbox = boxes[0];
    assert!(bbox.x.abs() < 1.0, "clamped to the left edge: {bbox:?}");
    assert!((bbox.max_x() - 50.0).abs() < 1.0, "{bbox:?}");
    assert!((bbox.y - 50.0).abs() < 1.0 && (bbox.max_y() - 60.0).abs() < 1.0);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert!(notatus.tools.draw_box.is_none(), "no drawing left behind");
    });
}

#[gpui::test]
fn move_released_off_canvas_ends_its_undo_step(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let inside = canvas.screen((40.0, 40.0));
    canvas.drag_and_release(MouseButton::Left, (20.0, 20.0), (40.0, 40.0), inside);
    let release = canvas.off_canvas_left(40.0);

    // Drag the box body left, past the canvas edge.
    canvas.drag_and_release(MouseButton::Left, (30.0, 30.0), (25.0, 30.0), release);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert!(notatus.tools.bbox_edit.is_none(), "the edit ended");
    });
    let moved = canvas.boxes()[0];
    assert!(
        moved.x.abs() < 1.0,
        "moved to where it was released: {moved:?}"
    );

    // A second move is its own undo step, not merged into the first.
    let inside = canvas.screen((20.0, 10.0));
    canvas.drag_and_release(MouseButton::Left, (10.0, 30.0), (20.0, 10.0), inside);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        notatus.state.undo();
    });
    let after_undo = canvas.boxes()[0];
    assert!((after_undo.x - moved.x).abs() < 0.01 && (after_undo.y - moved.y).abs() < 0.01);
}

#[gpui::test]
fn pan_released_off_canvas_stops_panning(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let release = canvas.off_canvas_left(50.0);

    canvas.drag_and_release(MouseButton::Middle, (50.0, 50.0), (30.0, 50.0), release);

    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert!(notatus.tools.pan.is_none());
    });
}

#[gpui::test]
fn clicks_elsewhere_do_not_touch_the_canvas(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let elsewhere = canvas.off_canvas_left(50.0);
    let revision = canvas
        .view
        .update(&mut canvas.cx, |notatus, _| notatus.state.revision());

    canvas
        .cx
        .simulate_mouse_down(elsewhere, MouseButton::Left, Modifiers::none());
    canvas
        .cx
        .simulate_mouse_up(elsewhere, MouseButton::Left, Modifiers::none());
    canvas.cx.run_until_parked();

    assert!(canvas.boxes().is_empty());
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert_eq!(notatus.state.revision(), revision);
    });
}

#[gpui::test]
fn click_with_jitter_on_a_large_image_draws_nothing(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    // A 4000 pixel image shrunk to fit: a two-screen-pixel wobble covers many
    // image pixels.
    canvas.view.update(&mut canvas.cx, |notatus, cx| {
        let asset = notatus
            .state
            .add_local_image_asset("/tmp/notatus-large.png", 4000, 4000)
            .unwrap();
        notatus.state.select_asset(asset).unwrap();
        cx.notify();
    });
    canvas.cx.run_until_parked();
    let start = canvas.screen((50.0, 50.0));
    let wobble = start + gpui::point(px(2.0), px(2.0));
    let none = Modifiers::none();

    canvas.cx.simulate_mouse_move(start, None, none);
    canvas
        .cx
        .simulate_mouse_down(start, MouseButton::Left, none);
    canvas
        .cx
        .simulate_mouse_move(wobble, MouseButton::Left, none);
    canvas.cx.simulate_mouse_up(wobble, MouseButton::Left, none);
    canvas.cx.run_until_parked();

    assert!(canvas.boxes().is_empty());
}

/// Screen pixels shown per image pixel, for the 100 pixel wide test image.
fn pixels_per_image_pixel(canvas: &mut Canvas) -> f32 {
    let scale = canvas.cx.update(|window, _| window.scale_factor());
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        let layout = notatus.canvas_image_layout.borrow().unwrap();
        f32::from(layout.image_bounds.size.width) * scale / 100.0
    })
}

#[gpui::test]
fn zoom_is_measured_against_the_image_pixels(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let fit = pixels_per_image_pixel(&mut canvas);
    let percent = |canvas: &mut Canvas| {
        let view = canvas.view.clone();
        canvas
            .cx
            .update(|window, cx| view.read(cx).zoom_percent(window))
    };
    assert!(fit > 1.0, "a small image is enlarged to fit");
    assert_eq!(percent(&mut canvas), Some((fit * 100.0).round() as u32));

    canvas.cx.simulate_keystrokes("secondary-1");
    canvas.cx.run_until_parked();

    assert!((pixels_per_image_pixel(&mut canvas) - 1.0).abs() < 0.001);
    assert_eq!(percent(&mut canvas), Some(100));
}

impl Canvas {
    fn click(&mut self, at: (f64, f64)) {
        let at = self.screen(at);
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.cx.simulate_click(at, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Points in each polygon.
    fn polygons(&mut self) -> Vec<usize> {
        self.view.update(&mut self.cx, |notatus, _| {
            notatus
                .state
                .dataset()
                .annotations
                .iter()
                .filter_map(|annotation| match &annotation.geometry {
                    AnnotationGeometry::Polygon(polygon) => Some(polygon.points.len()),
                    _ => None,
                })
                .collect()
        })
    }

    fn is_drawing_polygon(&mut self) -> bool {
        self.view.update(&mut self.cx, |notatus, _| {
            notatus.tools.draw_polygon.is_some()
        })
    }

    fn pan(&mut self) -> (f32, f32) {
        self.view.update(&mut self.cx, |notatus, _| {
            (notatus.tools.viewport.pan_x, notatus.tools.viewport.pan_y)
        })
    }
}

#[gpui::test]
fn enter_closes_a_polygon(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawPolygon);
    canvas.click((20.0, 20.0));
    canvas.click((60.0, 20.0));

    canvas.cx.simulate_keystrokes("enter");
    assert!(
        canvas.is_drawing_polygon(),
        "two points are not a shape yet"
    );

    canvas.click((60.0, 60.0));
    canvas.cx.simulate_keystrokes("enter");

    assert_eq!(canvas.polygons(), [3]);
    assert!(!canvas.is_drawing_polygon());
}

#[gpui::test]
fn clicking_the_first_point_closes_a_polygon(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawPolygon);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        notatus.tools.viewport.zoom = 0.9;
    });
    canvas.click((20.0, 20.0));
    canvas.click((60.0, 20.0));
    canvas.click((60.0, 60.0));
    canvas.click((20.2, 20.2));

    assert_eq!(canvas.polygons(), [3], "the closing click adds no point");

    // The rest of a double-click there must not fit the image.
    let first = canvas.screen((20.0, 20.0));
    canvas.cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: first,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert_eq!(notatus.tools.viewport.zoom, 0.9);
    });
}

#[gpui::test]
fn holding_space_drags_the_view_instead_of_drawing(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let space = Keystroke::parse("space").unwrap();
    canvas.cx.simulate_event(KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    let start = canvas.screen((50.0, 50.0));
    let end = start + gpui::point(px(-30.0), px(12.0));

    let (left, none) = (MouseButton::Left, Modifiers::none());
    canvas.cx.simulate_mouse_move(start, None, none);
    canvas.cx.simulate_mouse_down(start, left, none);
    canvas.cx.simulate_mouse_move(end, left, none);
    canvas.cx.simulate_mouse_up(end, left, none);
    canvas.cx.run_until_parked();
    assert!(canvas.boxes().is_empty());

    // Released: the same drag draws again.
    let held = canvas.pan();
    canvas.cx.simulate_event(KeyUpEvent { keystroke: space });
    let inside = canvas.screen((70.0, 70.0));
    canvas.drag_and_release(MouseButton::Left, (40.0, 40.0), (70.0, 70.0), inside);
    assert_eq!(canvas.boxes().len(), 1);
    assert_eq!(held, (-30.0, 12.0));
    assert_eq!(canvas.pan(), held);
}

#[gpui::test]
fn a_fitted_image_stays_clear_of_the_toolbar(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    canvas.view.update(&mut canvas.cx, |notatus, cx| {
        let tall = notatus
            .state
            .add_local_image_asset("/tmp/notatus-tall.png", 300, 400)
            .unwrap();
        notatus.state.select_asset(tall).unwrap();
        cx.notify();
    });
    canvas.cx.run_until_parked();

    let toolbar = canvas.cx.debug_bounds("canvas-toolbar").unwrap();
    let corner = canvas.screen((0.0, 0.0));
    assert!(corner.y >= toolbar.bottom(), "{corner:?} {toolbar:?}");
}

impl Canvas {
    fn scroll(&mut self, at: gpui::Point<Pixels>, delta: ScrollDelta, modifiers: Modifiers) {
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta,
            modifiers,
            ..Default::default()
        });
        self.cx.run_until_parked();
    }

    fn zoom(&mut self) -> f32 {
        self.view
            .update(&mut self.cx, |notatus, _| notatus.tools.viewport.zoom)
    }

    /// Whether the image pixel `at` is still where it was, at `before`.
    fn stayed(&mut self, at: (f64, f64), before: gpui::Point<Pixels>) -> bool {
        (self.screen(at) - before).magnitude() < 0.5
    }
}

#[gpui::test]
fn scrolling_the_wheel_up_zooms_in_on_the_pointer(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let pointer = canvas.screen((30.0, 70.0));
    let wheel = |lines| ScrollDelta::Lines(gpui::point(0.0, lines));

    canvas.scroll(pointer, wheel(3.0), Modifiers::none());
    assert!(canvas.zoom() > 1.0, "{}", canvas.zoom());
    assert!(canvas.stayed((30.0, 70.0), pointer));

    canvas.scroll(pointer, wheel(-3.0), Modifiers::none());
    assert!((canvas.zoom() - 1.0).abs() < 0.001);
}

#[gpui::test]
fn two_fingers_on_a_trackpad_pan(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let pointer = canvas.screen((30.0, 70.0));
    let fingers = ScrollDelta::Pixels(gpui::point(px(-12.0), px(25.0)));

    canvas.scroll(pointer, fingers, Modifiers::none());
    assert_eq!(canvas.pan(), (-12.0, 25.0));
    assert_eq!(canvas.zoom(), 1.0);

    // With Ctrl (Cmd on macOS) they zoom instead.
    let under_pointer = (30.0, 70.0);
    let before = canvas.screen(under_pointer);
    let secondary = canvas.cx.update(|_, cx| Modifiers::secondary_key(cx));
    canvas.scroll(before, fingers, secondary);
    assert!(canvas.zoom() > 1.0);
    assert!(canvas.stayed(under_pointer, before));
}

#[gpui::test]
fn pinching_scales_the_image_with_the_fingers(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let position = canvas.screen((30.0, 70.0));
    // Fingers spread to three times their distance, then back to half of it.
    // Each event carries the change in scale since the one before.
    for gesture in [[0.5, 0.5, 1.0], [-0.1, -0.2, -0.2]] {
        let before = canvas.zoom();
        let total: f32 = 1.0 + gesture.iter().sum::<f32>();
        for (phase, delta) in std::iter::once((TouchPhase::Started, 0.0))
            .chain(gesture.map(|delta| (TouchPhase::Moved, delta)))
            .chain(std::iter::once((TouchPhase::Ended, 0.0)))
        {
            canvas.cx.simulate_event(PinchEvent {
                position,
                delta,
                modifiers: Modifiers::none(),
                phase,
            });
        }
        canvas.cx.run_until_parked();

        let scaled = canvas.zoom() / before;
        assert!((scaled - total).abs() < 0.001, "{scaled} for {total}");
        assert!(canvas.stayed((30.0, 70.0), position));
    }
}

impl Canvas {
    /// Asserts the picture is drawn exactly where boxes and clicks take it to
    /// be. Compares with what was drawn, not with the layout alone.
    fn assert_image_under_its_boxes(&mut self, when: &str) {
        let drawn = self.cx.debug_bounds("canvas-image").unwrap();
        let expected = self.view.update(&mut self.cx, |notatus, _| {
            notatus.canvas_image_layout.borrow().unwrap().image_bounds
        });
        let off = (drawn.origin - expected.origin).magnitude()
            + (drawn.bottom_right() - expected.bottom_right()).magnitude();
        assert!(off < 0.5, "{when}: drawn at {drawn:?}, not {expected:?}");
    }
}

#[gpui::test]
fn the_image_stays_under_its_boxes(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    canvas.assert_image_under_its_boxes("fitted");
    let pointer = canvas.screen((30.0, 70.0));

    let wheel = ScrollDelta::Lines(gpui::point(0.0, 1.0));
    canvas.scroll(pointer, wheel, Modifiers::none());
    canvas.assert_image_under_its_boxes("after one wheel notch");

    let fingers = ScrollDelta::Pixels(gpui::point(px(-12.0), px(25.0)));
    canvas.scroll(pointer, fingers, Modifiers::none());
    canvas.assert_image_under_its_boxes("after a pan");
}

#[gpui::test]
fn going_back_to_an_image_shows_it_in_place(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    canvas.view.update(&mut canvas.cx, |notatus, cx| {
        notatus
            .state
            .add_local_image_asset("/tmp/notatus-wide.png", 400, 100)
            .unwrap();
        cx.notify();
    });
    for key in ["d", "a", "d", "a"] {
        canvas.cx.simulate_keystrokes(key);
        canvas.cx.run_until_parked();
        canvas.assert_image_under_its_boxes(key);
    }
}

#[gpui::test]
fn the_zoom_level_does_not_wait_for_a_frame(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let view = canvas.view.clone();
    let (before, after) = canvas.cx.update(|window, cx| {
        let before = view.read(cx).zoom_percent(window).unwrap();
        view.update(cx, |notatus, cx| notatus.zoom_canvas(2.0, cx));
        (before, view.read(cx).zoom_percent(window).unwrap())
    });
    assert!(after.abs_diff(before * 2) <= 1, "{before} then {after}");
}

impl Canvas {
    /// Adds a 4000 pixel image, shrunk to about a quarter to fit, with one
    /// selected box on it. Positions passed to `at` are its own pixels.
    fn open_large_with_box(cx: &mut TestAppContext, bbox: (f64, f64, f64, f64)) -> Self {
        let mut canvas = Self::open(cx, AnnotationTool::DrawBox);
        canvas.view.update(&mut canvas.cx, |notatus, cx| {
            let label = notatus.state.selected_label().unwrap();
            let asset = notatus
                .state
                .add_local_image_asset("/tmp/notatus-large.png", 4000, 4000)
                .unwrap();
            notatus.state.select_asset(asset).unwrap();
            let (x, y, w, h) = bbox;
            let bbox = BoundingBox::from_xywh(x, y, w, h).unwrap();
            let id = notatus
                .state
                .add_human_bbox(asset, label, bbox, None)
                .unwrap();
            notatus.state.select_annotation(Some(id)).unwrap();
            cx.notify();
        });
        canvas.cx.run_until_parked();
        canvas
    }

    fn at(&mut self, (x, y): (f64, f64)) -> gpui::Point<Pixels> {
        self.screen((x / 40.0, y / 40.0))
    }

    fn drag_on_large(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (from, to) = (self.at(from), self.at(to));
        let (left, none) = (MouseButton::Left, Modifiers::none());
        self.cx.simulate_mouse_move(from, None, none);
        self.cx.simulate_mouse_down(from, left, none);
        self.cx.simulate_mouse_move(to, left, none);
        self.cx.simulate_mouse_up(to, left, none);
        self.cx.run_until_parked();
    }

    /// Asserts the only box is within a pixel of `expected`.
    fn assert_box(&mut self, expected: (f64, f64, f64, f64), when: &str) {
        let bbox = self.boxes()[0];
        let (x, y, w, h) = expected;
        let off = [bbox.x - x, bbox.y - y, bbox.width - w, bbox.height - h];
        assert!(off.iter().all(|off| off.abs() < 1.0), "{when}: {bbox:?}");
    }
}

#[gpui::test]
fn a_dragged_edge_keeps_its_distance_from_the_pointer(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open_large_with_box(cx, (1000.0, 1000.0, 1500.0, 1500.0));

    // Grabbed 20 pixels inside the left edge, moved 200 to the left.
    canvas.drag_on_large((1020.0, 1700.0), (820.0, 1700.0));

    canvas.assert_box((800.0, 1000.0, 1700.0, 1500.0), "left edge");
}

#[gpui::test]
fn an_edge_grabbed_from_outside_reaches_the_image_border(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open_large_with_box(cx, (1000.0, 1000.0, 1500.0, 1500.0));

    canvas.drag_on_large((985.0, 1700.0), (-100.0, 1700.0));

    canvas.assert_box((0.0, 1000.0, 2500.0, 1500.0), "left edge");
}

#[gpui::test]
fn clicking_a_selected_box_does_not_change_it(cx: &mut TestAppContext) {
    let start = (1000.0, 1000.0, 1500.0, 1500.0);
    let mut canvas = Canvas::open_large_with_box(cx, start);
    let before = canvas.boxes();
    let revision = canvas
        .view
        .update(&mut canvas.cx, |notatus, _| notatus.state.revision());

    // Just inside the left edge, on a corner, and in the middle, each with
    // the wobble of a real click.
    for at in [(1020.0, 1700.0), (1005.0, 1005.0), (1700.0, 1700.0)] {
        canvas.drag_on_large(at, at);
        canvas.drag_on_large(at, (at.0 + 8.0, at.1 + 8.0));
    }

    assert_eq!(canvas.boxes(), before);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        assert_eq!(notatus.state.revision(), revision, "nothing to undo");
    });
}

#[gpui::test]
fn a_small_box_can_be_moved_by_its_middle(cx: &mut TestAppContext) {
    // About 14 screen pixels: smaller than its resize handles.
    let mut canvas = Canvas::open_large_with_box(cx, (1000.0, 1000.0, 60.0, 60.0));

    canvas.drag_on_large((1030.0, 1030.0), (1230.0, 1130.0));
    canvas.assert_box((1200.0, 1100.0, 60.0, 60.0), "moved");

    // Its corners still resize it.
    canvas.drag_on_large((1260.0, 1160.0), (1360.0, 1260.0));
    canvas.assert_box((1200.0, 1100.0, 160.0, 160.0), "resized");
}

/// Opens the polygon tool on an image that already has one box, with three
/// points placed.
fn open_with_half_a_polygon(cx: &mut TestAppContext) -> Canvas {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let inside = canvas.screen((90.0, 90.0));
    canvas.drag_and_release(MouseButton::Left, (70.0, 70.0), (90.0, 90.0), inside);
    canvas.view.update(&mut canvas.cx, |notatus, cx| {
        notatus.set_canvas_tool(AnnotationTool::DrawPolygon, cx);
    });
    canvas.cx.run_until_parked();
    for point in [(20.0, 20.0), (60.0, 20.0), (60.0, 60.0)] {
        canvas.click(point);
    }
    assert_eq!(canvas.points(), 3);
    canvas
}

impl Canvas {
    /// Points placed in the polygon being drawn.
    fn points(&mut self) -> usize {
        self.view.update(&mut self.cx, |notatus, _| {
            notatus.tools.polygon_point_count()
        })
    }

    fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }
}

#[gpui::test]
fn undo_takes_back_one_polygon_point_and_nothing_else(cx: &mut TestAppContext) {
    let mut canvas = open_with_half_a_polygon(cx);

    canvas.press("secondary-z");
    assert_eq!(canvas.points(), 2);
    assert_eq!(canvas.boxes().len(), 1, "the earlier box stays");

    canvas.press("secondary-z secondary-shift-z");
    assert_eq!(canvas.points(), 2, "redo puts the point back");

    canvas.press("secondary-shift-z secondary-shift-z");
    assert_eq!(canvas.points(), 3, "and stops at the last one placed");

    // Once every point is gone, undo goes on to what came before.
    canvas.press("secondary-z secondary-z secondary-z");
    assert!(!canvas.is_drawing_polygon());
    assert_eq!(canvas.boxes().len(), 1);
    canvas.press("secondary-z");
    assert!(canvas.boxes().is_empty());
}

#[gpui::test]
fn undo_while_dragging_out_a_box_only_drops_that_box(cx: &mut TestAppContext) {
    let mut canvas = Canvas::open(cx, AnnotationTool::DrawBox);
    let inside = canvas.screen((90.0, 90.0));
    canvas.drag_and_release(MouseButton::Left, (70.0, 70.0), (90.0, 90.0), inside);
    let (from, to) = (canvas.screen((10.0, 10.0)), canvas.screen((40.0, 40.0)));
    let none = Modifiers::none();
    canvas.cx.simulate_mouse_down(from, MouseButton::Left, none);
    canvas.cx.simulate_mouse_move(to, MouseButton::Left, none);

    canvas.press("secondary-z");
    canvas.cx.simulate_mouse_up(to, MouseButton::Left, none);
    canvas.cx.run_until_parked();

    let boxes = canvas.boxes();
    assert_eq!(boxes.len(), 1);
    assert!(boxes[0].x > 60.0, "the finished one stays: {boxes:?}");
}

#[gpui::test]
fn fitting_the_view_keeps_the_polygon_being_drawn(cx: &mut TestAppContext) {
    let mut canvas = open_with_half_a_polygon(cx);

    canvas.press("f");
    assert_eq!(canvas.points(), 3);

    canvas.press("enter");
    assert_eq!(canvas.polygons(), [3]);
}

#[gpui::test]
fn changing_tools_keeps_the_polygon_being_drawn(cx: &mut TestAppContext) {
    let mut canvas = open_with_half_a_polygon(cx);

    canvas.press("b");
    // Away from the polygon tool, undo is about the project again.
    canvas.press("secondary-z");
    assert!(canvas.boxes().is_empty());

    canvas.press("p");
    assert_eq!(canvas.points(), 3);
}

#[gpui::test]
fn changing_images_keeps_the_polygon_being_drawn(cx: &mut TestAppContext) {
    let mut canvas = open_with_half_a_polygon(cx);
    canvas.view.update(&mut canvas.cx, |notatus, _| {
        let first = notatus.state.selected_asset().unwrap();
        notatus
            .state
            .add_local_image_asset("/tmp/notatus-second.png", 100, 100)
            .unwrap();
        notatus.state.select_asset(first).unwrap();
    });

    canvas.press("d");
    assert_eq!(canvas.points(), 0, "it belongs to the first image");
    canvas.click((30.0, 30.0));
    assert_eq!(canvas.points(), 1);

    canvas.press("a");
    assert_eq!(canvas.points(), 3);
    canvas.press("d");
    assert_eq!(canvas.points(), 1);
}

#[gpui::test]
fn images_shown_long_ago_are_let_go(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, view) = open_test_window(cx);
    view.update(cx, |notatus, cx| {
        for name in ["a", "b", "c", "d"] {
            let path = dir.path().join(format!("{name}.png"));
            image::RgbImage::new(8, 8).save(&path).unwrap();
            notatus
                .state
                .add_local_image_asset(path.to_string_lossy(), 8, 8)
                .unwrap();
        }
        // Room for three decoded images.
        let room = 3 * 8 * 8 * 4;
        notatus
            .images
            .update(cx, |images, _| images.set_budget(room));
        let first = notatus.state.dataset().assets[0].id;
        notatus.state.select_asset(first).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    let step = |direction, cx: &mut TestAppContext| {
        view.update(cx, |notatus, cx| notatus.step_media(direction, false, cx));
        cx.run_until_parked();
        view.read_with(cx, |notatus, cx| notatus.images.read(cx).names())
    };

    step(Direction::Next, cx);
    assert_eq!(step(Direction::Next, cx), ["a.png", "b.png", "c.png"]);
    assert_eq!(step(Direction::Next, cx), ["b.png", "c.png", "d.png"]);
    // Going back keeps what was shown last, not what was opened last.
    assert_eq!(step(Direction::Previous, cx), ["b.png", "d.png", "c.png"]);

    // The two latest stay even when they alone take too much.
    view.update(cx, |notatus, cx| {
        notatus.images.update(cx, |images, _| images.set_budget(1));
    });
    assert_eq!(step(Direction::Next, cx), ["c.png", "d.png"]);
}
