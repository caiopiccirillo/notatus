//! Project files that change on disk while the project is open, as they do
//! when someone runs `git pull` or `dvc checkout` next to the app.

use super::support::open_test_window;
use crate::app::autosave::AUTOSAVE_DELAY;
use crate::app::project_commands::{open_recent_project, reload_project};
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use gpui_component::{Root, WindowExt as _};
use notatus_storage::{LocalProjectStore, ProjectStore as _, RECOVERY_DIR};
use std::path::Path;

fn labels_in(dir: &Path) -> Vec<String> {
    let dataset = LocalProjectStore::new(dir).load_dataset().unwrap();
    dataset.labels.into_iter().map(|label| label.name).collect()
}

/// Labels in the one backup made in the project.
fn labels_in_backup(dir: &Path) -> Vec<String> {
    let backups: Vec<_> = std::fs::read_dir(dir.join(RECOVERY_DIR))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    labels_in(&backups[0])
}

/// Adds a label to the project the way another program would.
fn change_on_disk(dir: &Path, label: &str) {
    let store = LocalProjectStore::new(dir);
    let mut dataset = store.load_dataset().unwrap();
    dataset.add_label(label);
    store.save_dataset(&dataset).unwrap();
}

fn labels_shown(view: &gpui::Entity<NotatusWindow>, cx: &mut TestAppContext) -> Vec<String> {
    view.read_with(cx, |notatus, _| {
        let labels = &notatus.state.dataset().labels;
        labels.iter().map(|label| label.name.clone()).collect()
    })
}

/// Opens a project holding the label "base".
fn open_project(
    dir: &Path,
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, gpui::Entity<NotatusWindow>) {
    LocalProjectStore::new(dir).initialize("demo").unwrap();
    change_on_disk(dir, "base");
    let (window, view) = open_test_window(cx);
    cx.update_window(window.into(), |_, window, cx| {
        open_recent_project(view.downgrade(), dir.to_path_buf(), window, cx)
    })
    .unwrap();
    cx.run_until_parked();
    (window, view)
}

/// Opens that project, lets another program add "theirs", and then adds
/// "mine" in the window and waits for the autosave.
fn edit_after_a_change_on_disk(
    dir: &Path,
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, gpui::Entity<NotatusWindow>) {
    let (window, view) = open_project(dir, cx);
    change_on_disk(dir, "theirs");
    view.update(cx, |notatus, cx| {
        notatus.state.add_label("mine");
        cx.notify();
    });
    cx.run_until_parked();
    cx.executor().advance_clock(AUTOSAVE_DELAY);
    cx.run_until_parked();
    (window, view)
}

fn notifications(window: WindowHandle<Root>, cx: &mut TestAppContext) -> usize {
    cx.update_window(window.into(), |_, window, cx| {
        window.notifications(cx).len()
    })
    .unwrap()
}

/// Clicks a button in the notification that asks which version to keep.
fn answer(button: &'static str, window: WindowHandle<Root>, cx: &mut TestAppContext) {
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    // Past the entrance animation, which moves it.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let bounds = cx.debug_bounds(button).expect("the button is shown");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn autosave_leaves_files_changed_on_disk_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = edit_after_a_change_on_disk(dir.path(), cx);

    assert_eq!(labels_in(dir.path()), ["base", "theirs"]);
    assert_eq!(labels_shown(&view, cx), ["base", "mine"]);
    view.read_with(cx, |notatus, _| {
        assert!(notatus.state.is_dirty());
        assert_eq!(notatus.save_status(), "Changed on disk");
    });
    assert_eq!(notifications(window, cx), 1, "the person is asked");
}

#[gpui::test]
fn more_edits_and_ctrl_s_do_not_overwrite_either(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = edit_after_a_change_on_disk(dir.path(), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.clear_notifications(cx)
    })
    .unwrap();
    view.update(cx, |notatus, cx| {
        notatus.state.add_label("mine too");
        cx.notify();
    });
    cx.executor().advance_clock(AUTOSAVE_DELAY * 4);
    cx.run_until_parked();

    cx.simulate_keystrokes(window.into(), "secondary-s");
    cx.run_until_parked();

    assert_eq!(labels_in(dir.path()), ["base", "theirs"]);
    assert_eq!(notifications(window, cx), 1, "saving asks again");
}

#[gpui::test]
fn keeping_mine_backs_up_the_version_on_disk(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = edit_after_a_change_on_disk(dir.path(), cx);

    answer("disk-changes-keep", window, cx);

    assert_eq!(labels_in(dir.path()), ["base", "mine"]);
    assert_eq!(labels_in_backup(dir.path()), ["base", "theirs"]);
    view.read_with(cx, |notatus, _| {
        assert_eq!(notatus.save_status(), "Saved");
    });

    // Autosave works again afterwards.
    view.update(cx, |notatus, cx| {
        notatus.state.add_label("later");
        cx.notify();
    });
    cx.run_until_parked();
    cx.executor().advance_clock(AUTOSAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(labels_in(dir.path()), ["base", "mine", "later"]);
}

#[gpui::test]
fn loading_the_disk_version_backs_up_mine(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = edit_after_a_change_on_disk(dir.path(), cx);

    answer("disk-changes-load", window, cx);

    assert_eq!(labels_shown(&view, cx), ["base", "theirs"]);
    assert_eq!(labels_in(dir.path()), ["base", "theirs"]);
    assert_eq!(labels_in_backup(dir.path()), ["base", "mine"]);
    view.read_with(cx, |notatus, _| {
        assert_eq!(notatus.save_status(), "Saved");
    });
}

#[gpui::test]
fn closing_does_not_overwrite_files_changed_on_disk(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, _) = edit_after_a_change_on_disk(dir.path(), cx);

    let closed = VisualTestContext::from_window(window.into(), cx).simulate_close();
    cx.run_until_parked();

    assert!(!closed);
    assert_eq!(
        cx.windows().len(),
        1,
        "it asks before losing either version"
    );
    assert_eq!(labels_in(dir.path()), ["base", "theirs"]);
}

/// Leaves the window for another program and comes back.
fn switch_away_and_back(window: WindowHandle<Root>, cx: &mut TestAppContext) {
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.deactivate_window();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

#[gpui::test]
fn coming_back_to_the_window_notices_changes_before_any_edit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = open_project(dir.path(), cx);
    switch_away_and_back(window, cx);
    assert_eq!(notifications(window, cx), 0, "nothing changed yet");

    change_on_disk(dir.path(), "theirs");
    switch_away_and_back(window, cx);
    assert_eq!(notifications(window, cx), 1);

    answer("disk-changes-load", window, cx);
    assert_eq!(labels_shown(&view, cx), ["base", "theirs"]);
    assert!(
        !dir.path().join(RECOVERY_DIR).exists(),
        "there was nothing of mine to keep"
    );
}

#[gpui::test]
fn the_question_goes_away_when_the_files_are_put_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = open_project(dir.path(), cx);
    let labels = dir.path().join(notatus_storage::LABELS_FILE);
    let before = std::fs::read(&labels).unwrap();
    change_on_disk(dir.path(), "theirs");
    switch_away_and_back(window, cx);
    assert_eq!(notifications(window, cx), 1);

    std::fs::write(&labels, before).unwrap();
    switch_away_and_back(window, cx);

    // Past the exit animation.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(notifications(window, cx), 0);
    view.read_with(cx, |notatus, _| assert_eq!(notatus.save_status(), "Saved"));
}

#[gpui::test]
fn autosave_resumes_when_the_files_are_put_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, _) = edit_after_a_change_on_disk(dir.path(), cx);
    let store = LocalProjectStore::new(dir.path());
    let mut dataset = store.load_dataset().unwrap();
    dataset.labels.retain(|label| label.name != "theirs");
    store.save_dataset(&dataset).unwrap();

    switch_away_and_back(window, cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY);
    cx.run_until_parked();

    assert_eq!(labels_in(dir.path()), ["base", "mine"]);
}

#[gpui::test]
fn edits_made_while_the_disk_version_loads_are_kept_too(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (window, view) = edit_after_a_change_on_disk(dir.path(), cx);

    cx.update_window(window.into(), |_, window, cx| {
        reload_project(view.downgrade(), window, cx);
        view.update(cx, |notatus, cx| {
            notatus.state.add_label("late");
            cx.notify();
        });
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(labels_shown(&view, cx), ["base", "theirs"]);
    let copies = std::fs::read_dir(dir.path().join(RECOVERY_DIR)).unwrap();
    let kept: Vec<_> = copies
        .map(|copy| labels_in(&copy.unwrap().path()))
        .collect();
    let mine = ["base", "mine", "late"].map(String::from).to_vec();
    assert!(kept.contains(&mine), "{kept:?}");
}
