//! Work under way while another project replaces the open one.

use super::support::open_test_window;
use crate::UiState;
use crate::app::leaving::Leave;
use crate::app::media_import::import_dropped;
use crate::app::project_commands::save_project_as;
use crate::app::project_session::ProjectLocation;
use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{Entity, TestAppContext, WindowHandle};
use gpui_component::{Root, WindowExt as _};
use notatus_storage::{CLASSIFICATIONS_FILE, LocalProjectStore, ProjectStore as _};
use std::path::Path;

fn labels_in(folder: &Path) -> Vec<String> {
    let dataset = LocalProjectStore::new(folder).load_dataset().unwrap();
    dataset.labels.into_iter().map(|label| label.name).collect()
}

/// Opens a window on a saved project "mine" in `mine`, with another project
/// named "other" waiting in `other`.
fn open_beside_another(
    mine: &Path,
    other: &Path,
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, Entity<NotatusWindow>) {
    LocalProjectStore::new(other).initialize("other").unwrap();
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, cx| {
        notatus.project_location = ProjectLocation::local(mine);
        notatus.state.rename_project("mine").unwrap();
        notatus.save_now(cx);
    });
    cx.run_until_parked();
    (window, view)
}

/// Starts opening the project in `folder`, runs `meanwhile` before it has
/// loaded, and waits until everything settles.
fn open_and_meanwhile(
    window: WindowHandle<Root>,
    view: &Entity<NotatusWindow>,
    folder: &Path,
    cx: &mut TestAppContext,
    meanwhile: impl FnOnce(&mut NotatusWindow, &mut gpui::Context<NotatusWindow>),
) {
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |notatus, cx| {
            notatus.leave(Leave::OpenRecent(folder.to_path_buf()), window, cx);
        });
    })
    .unwrap();
    view.update(cx, |notatus, cx| {
        assert_eq!(project_name(notatus), "mine");
        meanwhile(notatus, cx);
        cx.notify();
    });
    cx.run_until_parked();
}

fn project_name(notatus: &NotatusWindow) -> &str {
    &notatus.state.dataset().manifest.project.name
}

#[gpui::test]
fn edits_made_while_another_project_opens_are_saved(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mine, other) = (dir.path().join("mine"), dir.path().join("other"));
    let (window, view) = open_beside_another(&mine, &other, cx);

    open_and_meanwhile(window, &view, &other, cx, |notatus, _| {
        notatus.state.add_label("late");
    });

    assert_eq!(labels_in(&mine), ["late"]);
    view.read_with(cx, |notatus, _| assert_eq!(project_name(notatus), "other"));
}

#[gpui::test]
fn edits_to_an_unsaved_project_while_another_opens_ask_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mine, other) = (dir.path().join("mine"), dir.path().join("other"));
    let (window, view) = open_beside_another(&mine, &other, cx);

    open_and_meanwhile(window, &view, &other, cx, |notatus, _| {
        notatus.project_location = ProjectLocation::Unsaved;
        notatus.state.add_label("late");
    });

    view.read_with(cx, |notatus, _| assert_eq!(project_name(notatus), "mine"));
    let asked = cx
        .update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked);
}

/// Puts the project in `folder` in the window, as opening it does.
fn switch_to(folder: &Path, view: &Entity<NotatusWindow>, cx: &mut TestAppContext) {
    let dataset = LocalProjectStore::new(folder).load_dataset().unwrap();
    view.update(cx, |notatus, cx| {
        notatus.state = UiState::from_dataset(dataset).unwrap();
        notatus.autosave.reset();
        notatus.project_location = ProjectLocation::local(folder);
        cx.notify();
    });
}

fn save_as(window: WindowHandle<Root>, view: &Entity<NotatusWindow>, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| {
        save_project_as(view.downgrade(), window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_copy_finished_after_a_switch_leaves_the_new_project_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let [mine, other, copy] = ["mine", "other", "copy"].map(|name| dir.path().join(name));
    let (window, view) = open_beside_another(&mine, &other, cx);
    save_as(window, &view, cx);
    let target = copy.clone();
    cx.simulate_new_path_selection(move |_| Some(target));
    while !copy.join(CLASSIFICATIONS_FILE).exists() {
        assert!(cx.executor().tick(), "the copy is never written");
    }

    switch_to(&other, &view, cx);
    cx.run_until_parked();

    view.read_with(cx, |notatus, _| {
        assert_eq!(project_name(notatus), "other");
        assert_eq!(notatus.project_location, ProjectLocation::local(&other));
    });
    let copied = LocalProjectStore::new(&copy).load_dataset().unwrap();
    assert_eq!(copied.manifest.project.name, "mine");
}

#[gpui::test]
fn a_folder_chosen_for_one_project_never_gets_another(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let [mine, other, copy] = ["mine", "other", "copy"].map(|name| dir.path().join(name));
    let (window, view) = open_beside_another(&mine, &other, cx);
    save_as(window, &view, cx);

    switch_to(&other, &view, cx);
    let target = copy.clone();
    cx.simulate_new_path_selection(move |_| Some(target));
    cx.run_until_parked();

    assert!(!copy.exists());
}

#[gpui::test]
fn images_read_for_one_project_never_land_in_another(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mine, other) = (dir.path().join("mine"), dir.path().join("other"));
    let (_, view) = open_beside_another(&mine, &other, cx);
    let image = dir.path().join("a.png");
    image::RgbImage::new(6, 2).save(&image).unwrap();
    view.update(cx, |notatus, cx| {
        let project = notatus.state.dataset().manifest.project.id;
        import_dropped(cx.weak_entity(), project, vec![image], cx);
    });

    switch_to(&other, &view, cx);
    cx.run_until_parked();

    view.read_with(cx, |notatus, _| {
        assert!(notatus.state.dataset().assets.is_empty());
        assert!(
            notatus
                .status_message
                .as_deref()
                .is_some_and(|message| message.contains("nothing was imported"))
        );
    });
}

#[gpui::test]
fn a_model_run_ends_with_its_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (mine, other) = (dir.path().join("mine"), dir.path().join("other"));
    let (window, view) = open_beside_another(&mine, &other, cx);

    open_and_meanwhile(window, &view, &other, cx, |notatus, _| {
        notatus.model_run.pretend_running(1, 8, 3);
    });

    view.read_with(cx, |notatus, _| {
        assert_eq!(project_name(notatus), "other");
        assert!(!notatus.model_run.is_running());
    });
}
