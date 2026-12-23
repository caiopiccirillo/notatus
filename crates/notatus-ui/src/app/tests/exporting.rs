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

#[gpui::test]
fn exporting_images_counts_them(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("car.png");
    image::RgbImage::new(8, 8).save(&image).unwrap();
    let (window, view) = open_test_window(cx);

    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |notatus, cx| {
            let label = notatus.state.add_label("Car");
            let asset = notatus
                .state
                .add_local_image_asset(image.to_string_lossy(), 8, 8)
                .unwrap();
            let bbox = BoundingBox::from_xywh(1.0, 1.0, 4.0, 4.0).unwrap();
            notatus
                .state
                .add_human_bbox(asset, label, bbox, None)
                .unwrap();
            notatus.export.finished_only = false;
            notatus.start_export(dir.path().join("out"), window, cx);
        });
    })
    .unwrap();
    let progress = view.read_with(cx, |notatus, _| notatus.export_progress().unwrap());
    assert_eq!((progress.done, progress.total), (0, 1));

    cx.run_until_parked();

    assert!(dir.path().join("out/yolo/images/train/car.png").exists());
    view.read_with(cx, |notatus, _| {
        assert!(notatus.export_progress().is_none())
    });
}

#[gpui::test]
fn closing_during_an_export_asks_first(cx: &mut TestAppContext) {
    let output = tempfile::tempdir().unwrap();
    let (window, view) = open_test_window(cx);

    let may_close = cx
        .update_window(window.into(), |_, window, cx| {
            view.update(cx, |notatus, cx| {
                seed_finished_media(notatus);
                let revision = notatus.state.revision();
                notatus.state.mark_revision_saved(revision);
                notatus.start_export(output.path().to_path_buf(), window, cx);
                notatus.should_close(window, cx)
            })
        })
        .unwrap();

    assert!(!may_close);
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked);

    // Confirming stops the export and closes, as nothing is unsaved.
    cx.simulate_keystrokes(window.into(), "enter");
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}
