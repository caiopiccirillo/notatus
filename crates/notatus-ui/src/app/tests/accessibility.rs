//! What screen readers announce.

use super::support::open_test_window;
use crate::app::window::{LeftDock, RightDock};
use gpui::{AppContext as _, TestAppContext};
use gpui_base::test_support::{ElementSnapshot, snapshots};
use notatus_core::BoundingBox;

#[gpui::test]
fn every_control_has_its_own_name(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, cx| {
        let person = notatus.state.add_label("Person");
        notatus.state.add_label("Car");
        let asset = notatus
            .state
            .add_local_image_asset("/tmp/a.png", 100, 100)
            .unwrap();
        let bbox = BoundingBox::from_xywh(1.0, 1.0, 5.0, 5.0).unwrap();
        notatus
            .state
            .add_human_bbox(asset, person, bbox, None)
            .unwrap();
        notatus
            .state
            .toggle_image_classification(asset, person)
            .unwrap();
        notatus
            .state
            .set_review_policy(notatus_core::ReviewPolicy::Everything);
        cx.notify();
    });

    for (left, right) in [
        (LeftDock::Media, RightDock::Annotations),
        (LeftDock::Labels, RightDock::Details),
    ] {
        view.update(cx, |notatus, cx| {
            notatus.left_dock = left;
            notatus.right_dock = right;
            cx.notify();
        });
        cx.run_until_parked();
        let elements = cx
            .update_window(window.into(), |_, window, _| snapshots(window))
            .unwrap();
        let controls: Vec<_> = elements
            .iter()
            .filter(|element| element.visible() && is_control(element))
            .collect();
        assert!(controls.len() > 10, "found {} controls", controls.len());

        let nameless: Vec<_> = controls
            .iter()
            .filter(|control| control.label().is_none_or(str::is_empty))
            // gpui-component's combobox has no way to name it, so the label
            // picker's name is on the group around it.
            .filter(|control| control.role() != Some(gpui::Role::ComboBox))
            .map(|control| format!("{:?} {:?}", control.role(), control.path().last()))
            .collect();
        assert!(nameless.is_empty(), "no name: {nameless:#?}");
    }
}

fn is_control(element: &ElementSnapshot) -> bool {
    use gpui::Role;
    matches!(
        element.role(),
        Some(
            Role::Button
                | Role::CheckBox
                | Role::ComboBox
                | Role::EditableComboBox
                | Role::Slider
                | Role::Switch
                | Role::Tab
                | Role::TextInput
                | Role::ProgressIndicator
                | Role::ListBoxOption
        )
    )
}
