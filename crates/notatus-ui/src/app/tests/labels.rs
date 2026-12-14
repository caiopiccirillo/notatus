//! Choosing and creating labels through the window.

use super::support::open_test_window;
use crate::app::window::{LeftDock, NotatusWindow};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use notatus_core::{BoundingBox, LabelId};

/// Labels "Person" and "Car", and a selected box labeled "Person".
fn seed(notatus: &mut NotatusWindow) -> [LabelId; 2] {
    let person = notatus.state.add_label("Person");
    let car = notatus.state.add_label("Car");
    let asset = notatus
        .state
        .add_local_image_asset("/tmp/a.png", 100, 100)
        .unwrap();
    let bbox = BoundingBox::from_xywh(1.0, 1.0, 5.0, 5.0).unwrap();
    let id = notatus
        .state
        .add_human_bbox(asset, person, bbox, None)
        .unwrap();
    notatus.state.select_annotation(Some(id)).unwrap();
    notatus.left_dock = LeftDock::Labels;
    [person, car]
}

fn box_label(view: &Entity<NotatusWindow>, cx: &TestAppContext) -> LabelId {
    view.read_with(cx, |notatus, _| {
        notatus.state.dataset().annotations[0].label_id
    })
}

#[gpui::test]
fn clicking_a_label_works_like_its_number_key(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    let [person, car] = view.update(cx, |notatus, cx| {
        cx.notify();
        seed(notatus)
    });
    cx.run_until_parked();

    let mut window_cx = VisualTestContext::from_window(window.into(), cx);
    let row = window_cx.debug_bounds("label-row-Car").expect("the row");
    window_cx.simulate_click(row.center(), Modifiers::default());
    assert_eq!(box_label(&view, cx), car);
    view.read_with(cx, |notatus, _| {
        assert_eq!(
            notatus.status_message.as_deref(),
            Some("Selected shape changed to Car. Press Esc first to label the next one instead")
        );
    });

    cx.simulate_keystrokes(window.into(), "1");
    assert_eq!(box_label(&view, cx), person);
}

#[gpui::test]
fn a_label_chosen_with_nothing_selected_is_for_the_next_shape(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    let [person, car] = view.update(cx, |notatus, _| seed(notatus));
    cx.run_until_parked();

    cx.simulate_keystrokes(window.into(), "escape 2");

    assert_eq!(box_label(&view, cx), person);
    view.read_with(cx, |notatus, _| {
        assert_eq!(notatus.state.selected_label(), Some(car));
    });
}
