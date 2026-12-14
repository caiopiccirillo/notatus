//! What the app remembers about how someone likes it.

use super::support::open_test_window;
use crate::app::preferences::UserPreferences;
use gpui::{AppContext as _, TestAppContext};
use gpui_component::{ActiveTheme as _, ThemeMode};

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
