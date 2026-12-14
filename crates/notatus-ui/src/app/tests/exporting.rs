//! Exporting through the window.

use super::support::open_test_window;
use crate::app::window::NotatusWindow;
use gpui::{AppContext as _, TestAppContext};
use gpui_component::WindowExt as _;
use notatus_core::{AssetStatus, BoundingBox};

/// Media marked done with one box, so the project is ready to export.
fn seed_finished_media(notatus: &mut NotatusWindow) {
    let label = notatus.state.add_label("Car");
    let asset = notatus
        .state
        .add_local_image_asset("/tmp/notatus-test.png", 100, 100)
        .unwrap();
    let bbox = BoundingBox::from_xywh(10.0, 10.0, 20.0, 20.0).unwrap();
    notatus
        .state
        .add_human_bbox(asset, label, bbox, None)
        .unwrap();
    notatus
        .state
        .set_asset_status(asset, AssetStatus::Done)
        .unwrap();
    // YOLO copies the images, and this one does not exist.
    notatus.export.yolo = false;
}

#[gpui::test]
fn exporting_leaves_the_window_responsive_until_it_finishes(cx: &mut TestAppContext) {
    let output = tempfile::tempdir().unwrap();
    let annotations = output.path().join("coco/annotations.json");
    let (window, view) = open_test_window(cx);

    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |notatus, cx| {
            seed_finished_media(notatus);
            notatus.start_export(output.path().to_path_buf(), window, cx);
            assert!(notatus.is_exporting());
            assert!(!annotations.exists(), "nothing is written while it starts");
        });
    })
    .unwrap();
    cx.run_until_parked();

    assert!(annotations.exists());
    view.read_with(cx, |notatus, _| {
        assert!(!notatus.is_exporting());
        assert!(
            notatus
                .status_message
                .as_deref()
                .is_some_and(|message| message.starts_with("Exported 1 object annotation"))
        );
    });
    let notifications = cx
        .update_window(window.into(), |_, window, cx| {
            window.notifications(cx).len()
        })
        .unwrap();
    assert_eq!(notifications, 1);
}

#[gpui::test]
fn a_second_export_waits_for_the_first(cx: &mut TestAppContext) {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let (window, view) = open_test_window(cx);

    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |notatus, cx| {
            seed_finished_media(notatus);
            notatus.start_export(first.path().to_path_buf(), window, cx);
            notatus.start_export(second.path().to_path_buf(), window, cx);
            assert_eq!(
                notatus.status_message.as_deref(),
                Some("An export is already in progress")
            );
        });
    })
    .unwrap();
    cx.run_until_parked();

    assert!(first.path().join("coco").exists());
    assert!(!second.path().join("coco").exists());
}
