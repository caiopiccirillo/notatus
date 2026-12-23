//! Getting back a project that was never saved, after the app went down.

use super::support::{open_test_window, press_keys};
use crate::app::autosave::AUTOSAVE_DELAY;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use gpui_component::{Root, WindowExt as _};
use notatus_storage::{LocalProjectStore, ProjectStore as _};
use std::path::Path;
use std::time::Duration;

type Session = (WindowHandle<Root>, Entity<NotatusWindow>);

/// Starts the app with its unsaved projects in `root`.
fn start(root: &Path, cx: &mut TestAppContext) -> Session {
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, cx| {
        notatus.unsaved.root = Some(root.to_path_buf());
        notatus.offer_leftover_project(cx);
    });
    cx.run_until_parked();
    (window, view)
}

/// Adds a label and waits for the copy to be written.
fn add_label(name: &str, view: &Entity<NotatusWindow>, cx: &mut TestAppContext) {
    view.update(cx, |notatus, cx| {
        notatus.state.add_label(name);
        cx.notify();
    });
    cx.run_until_parked();
    cx.executor().advance_clock(AUTOSAVE_DELAY);
    cx.run_until_parked();
}

/// Ends the session without any of what closing the window does.
fn crash((window, view): Session, cx: &mut TestAppContext) {
    drop(view);
    cx.update_window(window.into(), |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

fn offers(window: WindowHandle<Root>, cx: &mut TestAppContext) -> usize {
    cx.update_window(window.into(), |_, window, cx| {
        window.notifications(cx).len()
    })
    .unwrap()
}

fn click(button: &'static str, window: WindowHandle<Root>, cx: &mut TestAppContext) {
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    // Past the entrance animation, which moves it.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let bounds = cx.debug_bounds(button).expect("the button is shown");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn labels(view: &Entity<NotatusWindow>, cx: &mut TestAppContext) -> Vec<String> {
    view.read_with(cx, |notatus, _| {
        let labels = &notatus.state.dataset().labels;
        labels.iter().map(|label| label.name.clone()).collect()
    })
}

/// Projects and locks left in `root`.
fn files_in(root: &Path) -> usize {
    std::fs::read_dir(root).map_or(0, Iterator::count)
}

#[gpui::test]
fn work_lost_in_a_crash_is_offered_and_restored(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let session = start(root.path(), cx);
    assert_eq!(offers(session.0, cx), 0);
    add_label("Person", &session.1, cx);
    crash(session, cx);

    let session = start(root.path(), cx);
    assert_eq!(offers(session.0, cx), 1);
    click("leftover-restore", session.0, cx);

    assert_eq!(labels(&session.1, cx), ["Person"]);
    session.1.read_with(cx, |notatus, _| {
        assert_eq!(notatus.save_status(), "Not saved to disk");
        assert!(notatus.state.is_dirty(), "leaving it still asks");
    });

    // The restored project is kept the same way.
    add_label("Car", &session.1, cx);
    crash(session, cx);
    let session = start(root.path(), cx);
    click("leftover-restore", session.0, cx);
    assert_eq!(labels(&session.1, cx), ["Person", "Car"]);
}

#[gpui::test]
fn deleting_the_offered_work_offers_the_one_before(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    for name in ["first", "second"] {
        let session = start(root.path(), cx);
        add_label(name, &session.1, cx);
        crash(session, cx);
    }
    assert_eq!(files_in(root.path()), 4);

    let (window, view) = start(root.path(), cx);
    click("leftover-delete", window, cx);
    assert_eq!(files_in(root.path()), 2);
    click("leftover-restore", window, cx);

    assert_eq!(labels(&view, cx), ["first"]);
}

#[gpui::test]
fn another_window_does_not_offer_work_still_open(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let (_, open) = start(root.path(), cx);
    add_label("Person", &open, cx);

    let (window, _) = start(root.path(), cx);

    assert_eq!(offers(window, cx), 0);
}

#[gpui::test]
fn saving_the_project_deletes_the_copy(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("kept");
    let (window, view) = start(root.path(), cx);
    add_label("Person", &view, cx);
    assert_eq!(files_in(root.path()), 2);

    press_keys(window.into(), "secondary-s", cx);
    let chosen = target.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();

    let saved = LocalProjectStore::new(&target).load_dataset().unwrap();
    assert_eq!(saved.labels.len(), 1);
    assert_eq!(files_in(root.path()), 0);
}

#[gpui::test]
fn choosing_not_to_save_deletes_the_copy(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let (window, view) = start(root.path(), cx);
    add_label("Person", &view, cx);

    VisualTestContext::from_window(window.into(), cx).simulate_close();
    cx.run_until_parked();
    assert_eq!(files_in(root.path()), 2, "not before it is answered");
    // From "Save as…", round to "Don't save".
    press_keys(window.into(), "tab enter", cx);

    assert!(cx.windows().is_empty());
    assert_eq!(files_in(root.path()), 0);
}

#[gpui::test]
fn restoring_asks_about_work_already_started(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let session = start(root.path(), cx);
    add_label("Person", &session.1, cx);
    crash(session, cx);
    let (window, view) = start(root.path(), cx);
    add_label("new work", &view, cx);

    click("leftover-restore", window, cx);

    assert_eq!(labels(&view, cx), ["new work"]);
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked);
}
