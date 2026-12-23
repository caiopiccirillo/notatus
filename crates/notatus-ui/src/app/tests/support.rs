//! Helpers shared by the window tests.

use crate::app::window::NotatusWindow;
use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext,
    WindowHandle,
};
use gpui_component::Root;
use std::cell::RefCell;
use std::rc::Rc;

/// Opens a Notatus window the way the app does and returns its handle and
/// view, after the first layout.
pub(in crate::app) fn open_test_window(
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, gpui::Entity<NotatusWindow>) {
    cx.update(crate::app::init);
    let view_slot = Rc::new(RefCell::new(None));
    let slot = view_slot.clone();
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| NotatusWindow::new(window, cx));
        *slot.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let view = view_slot.borrow_mut().take().expect("window view");
    (window, view)
}

/// Presses each space-separated key as the platform does, a key down and then
/// its key up. A focused button acts on the key up, which
/// `simulate_keystrokes` never sends.
pub(in crate::app) fn press_keys(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    let os = cx.update(|cx| cx.platform_info().os);
    let mut cx = VisualTestContext::from_window(window, cx);
    for key in keys.split_whitespace() {
        let keystroke = Keystroke::parse_with_os(key, os).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    cx.run_until_parked();
}
