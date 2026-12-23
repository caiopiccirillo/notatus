//! Choosing and creating labels through the window.

use super::support::{open_test_window, press_keys};
use crate::app::window::{LeftDock, NotatusWindow};
use gpui::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use gpui_component::WindowExt as _;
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

fn label_names(view: &Entity<NotatusWindow>, cx: &TestAppContext) -> Vec<String> {
    view.read_with(cx, |notatus, _| {
        let labels = &notatus.state.dataset().labels;
        labels.iter().map(|label| label.name.clone()).collect()
    })
}

fn has_dialog(window: gpui::AnyWindowHandle, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap()
}

#[gpui::test]
fn a_new_label_is_named_as_it_is_made(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);

    cx.simulate_keystrokes(window.into(), "secondary-shift-l");
    cx.run_until_parked();
    cx.simulate_input(window.into(), "Truck");
    cx.simulate_keystrokes(window.into(), "enter");
    cx.run_until_parked();

    assert_eq!(label_names(&view, cx), ["Truck"]);
    assert!(!has_dialog(window.into(), cx));
    view.update(cx, |notatus, cx| notatus.undo(cx));
    assert!(label_names(&view, cx).is_empty(), "one undo step");
}

#[gpui::test]
fn a_taken_or_empty_name_keeps_the_question_open(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, _| notatus.state.add_label("Truck"));

    cx.simulate_keystrokes(window.into(), "secondary-shift-l");
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "enter");
    cx.run_until_parked();
    assert!(has_dialog(window.into(), cx), "no name yet");

    cx.simulate_input(window.into(), " truck");
    cx.simulate_keystrokes(window.into(), "enter");
    cx.run_until_parked();
    assert!(has_dialog(window.into(), cx), "the name is taken");

    cx.simulate_keystrokes(window.into(), "escape");
    cx.run_until_parked();
    assert_eq!(label_names(&view, cx), ["Truck"]);
}

#[gpui::test]
fn enter_pressed_on_the_keyboard_creates_the_label(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);

    press_keys(window.into(), "secondary-shift-l", cx);
    cx.simulate_input(window.into(), "Truck");
    press_keys(window.into(), "enter", cx);

    assert_eq!(label_names(&view, cx), ["Truck"]);
    assert!(!has_dialog(window.into(), cx));
}

#[gpui::test]
fn escape_creates_no_label(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);

    press_keys(window.into(), "secondary-shift-l", cx);
    cx.simulate_input(window.into(), "Truck");
    press_keys(window.into(), "escape", cx);

    assert!(label_names(&view, cx).is_empty());
    assert!(!has_dialog(window.into(), cx));
}
