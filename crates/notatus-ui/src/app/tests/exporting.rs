//! Exporting through the window.

use super::support::{open_test_window, press_keys};
use crate::app::export_commands::ExportWorkflowIssue;
use crate::app::window::NotatusWindow;
use gpui::{AppContext as _, Entity, TestAppContext, WindowHandle};
use gpui_component::Root;
use gpui_component::WindowExt as _;
use notatus_core::{AssetStatus, BoundingBox, ReviewPolicy};
use std::path::Path;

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
    ask_to_close_during_export(window, &view, output.path(), cx);

    // Choosing to stop ends the export and closes, as nothing is unsaved.
    press_keys(window.into(), "tab enter", cx);
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn enter_keeps_exporting_when_asked_to_close(cx: &mut TestAppContext) {
    let output = tempfile::tempdir().unwrap();
    let (window, view) = open_test_window(cx);
    ask_to_close_during_export(window, &view, output.path(), cx);

    // Enter takes the focused answer, the one that loses nothing.
    press_keys(window.into(), "enter", cx);
    assert_eq!(cx.windows().len(), 1);
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(!asked);
}

/// Starts an export of a saved project and asks to close the window during it.
fn ask_to_close_during_export(
    window: WindowHandle<Root>,
    view: &Entity<NotatusWindow>,
    output: &Path,
    cx: &mut TestAppContext,
) {
    let may_close = cx
        .update_window(window.into(), |_, window, cx| {
            view.update(cx, |notatus, cx| {
                seed_finished_media(notatus);
                let revision = notatus.state.revision();
                notatus.state.mark_revision_saved(revision);
                notatus.start_export(output.to_path_buf(), window, cx);
                notatus.should_close(window, cx)
            })
        })
        .unwrap();

    assert!(!may_close);
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked);
}

/// Opens the export dialog the way its shortcut does.
fn open_export_dialog(
    window: WindowHandle<Root>,
    view: &Entity<NotatusWindow>,
    cx: &mut TestAppContext,
) {
    view.update(cx, |notatus, _| seed_finished_media(notatus));
    press_keys(window.into(), "secondary-e", cx);
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked);
}

#[gpui::test]
fn enter_in_the_export_dialog_chooses_the_folder(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    open_export_dialog(window, &view, cx);
    let options = view.read_with(cx, |notatus, _| notatus.export);

    press_keys(window.into(), "enter", cx);

    assert!(cx.did_prompt_for_paths());
    // Enter went to the export, not to a format checkbox.
    view.read_with(cx, |notatus, _| assert_eq!(notatus.export, options));
}

#[gpui::test]
fn escape_closes_the_export_dialog_without_exporting(cx: &mut TestAppContext) {
    let (window, view) = open_test_window(cx);
    open_export_dialog(window, &view, cx);

    press_keys(window.into(), "escape", cx);

    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(!asked);
    assert!(!cx.did_prompt_for_paths());
}

#[gpui::test]
fn exporting_asks_for_review_when_every_image_waits_for_it(cx: &mut TestAppContext) {
    let (_, view) = open_test_window(cx);
    view.update(cx, |notatus, _| {
        seed_finished_media(notatus);
        assert_eq!(notatus.export_workflow_issue(), None);

        // Drawn shapes now wait for a second look.
        notatus.state.set_review_policy(ReviewPolicy::Everything);
        assert_eq!(
            notatus.export_workflow_issue(),
            Some(ExportWorkflowIssue::Review)
        );
    });
}
