//! What the app remembers about how someone likes it.

use super::support::open_test_window;
use crate::app::actions::OpenRecentProject;
use crate::app::preferences::UserPreferences;
use gpui::{AppContext as _, TestAppContext};
use gpui_component::{ActiveTheme as _, ThemeMode, WindowExt as _};
use notatus_storage::{LocalProjectStore, ProjectStore as _};

#[gpui::test]
fn a_chosen_theme_outlasts_the_session(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, _| {
        notatus.preferences = UserPreferences::at(Some(path.clone()));
    });
    let remembered = || UserPreferences::at(Some(path.clone())).get().theme;
    let toggle = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(crate::app::actions::ToggleTheme), cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |notatus, cx| notatus.sync_theme(window, cx));
    })
    .unwrap();
    assert!(!cx.update(|cx| cx.theme().is_dark()), "the system is light");

    toggle(cx);
    assert!(cx.update(|cx| cx.theme().is_dark()));
    assert_eq!(remembered(), Some(ThemeMode::Dark));

    // Back to what the system uses: follow it again.
    toggle(cx);
    assert!(!cx.update(|cx| cx.theme().is_dark()));
    assert_eq!(remembered(), None);
}

#[gpui::test]
fn view_options_are_remembered_except_hiding(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, _| {
        notatus.preferences = UserPreferences::at(Some(path.clone()));
    });

    // Crosshair on, label names off, annotations hidden.
    cx.simulate_keystrokes(window.into(), "c shift-l h");

    let next = UserPreferences::at(Some(path)).get().view;
    assert!(next.crosshair);
    assert!(!next.show_labels);
    assert!(
        !next.hide_annotations,
        "a project must not open looking empty"
    );
}

/// A project folder with one label, so it can be told apart once open.
fn project_with_label(dir: &std::path::Path, label: &str) {
    let store = LocalProjectStore::new(dir);
    let mut dataset = store.initialize("project").unwrap();
    dataset.add_label(label);
    store.save_dataset(&dataset).unwrap();
}

#[gpui::test]
fn recent_projects_open_again_and_missing_ones_are_dropped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    project_with_label(first.path(), "First");
    project_with_label(second.path(), "Second");
    let (window, view) = open_test_window(cx);
    let open = |path: &std::path::Path, cx: &mut TestAppContext| {
        let action = OpenRecentProject(path.to_path_buf());
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(action), cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let state = |cx: &TestAppContext| {
        view.read_with(cx, |notatus, _| {
            let labels = &notatus.state.dataset().labels;
            (
                labels.first().map(|label| label.name.clone()),
                notatus.recent_projects(),
            )
        })
    };

    open(first.path(), cx);
    open(second.path(), cx);
    // The open project is not offered again.
    assert_eq!(
        state(cx),
        (Some("Second".into()), vec![first.path().to_path_buf()])
    );

    let gone = first.path().to_path_buf();
    first.close().unwrap();
    open(&gone, cx);
    assert_eq!(state(cx), (Some("Second".into()), vec![]));
}

#[gpui::test]
fn opening_a_recent_project_asks_about_unsaved_work(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    project_with_label(dir.path(), "Saved");
    let (window, view) = open_test_window(cx);
    view.update(cx, |notatus, cx| {
        notatus.state.add_label("Unsaved");
        cx.notify();
    });

    let action = OpenRecentProject(dir.path().to_path_buf());
    let asked = cx
        .update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(action), cx);
        })
        .and_then(|()| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        })
        .unwrap();

    assert!(asked);
    view.read_with(cx, |notatus, _| {
        assert_eq!(notatus.state.dataset().labels[0].name, "Unsaved");
    });
}
