//! The dialog that names a label as it is made, so none is left called
//! "Label 3".

use crate::app::label_commands::add_colored_label;
use crate::app::window::{LeftDock, NotatusWindow};
use gpui::prelude::*;
use gpui::{App, Context, Window, px};
use gpui_component::WindowExt as _;
use gpui_component::dialog::DialogButtonProps;
use gpui_component::form::{field, v_form};
use gpui_component::input::{Input, InputState};
use notatus_core::Label;

/// Asks for a name and creates the label. Stays open while the name is empty
/// or taken, and cancelling creates nothing.
pub(super) fn open_new_label_dialog(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Person, car, road…"));
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let name = input.read(cx).value();
        let taken = view
            .read_with(cx, |notatus, _| {
                label_named(&notatus.state.dataset().labels, &name)
                    .map(|label| format!("There is already a label called \"{}\"", label.name))
            })
            .ok()
            .flatten();
        let name_field = field()
            .label("Name")
            .child(Input::new(&input).aria_label("Name").w_full())
            .when_some(taken, |field, error| field.error(error));
        let create_view = view.clone();
        let create_input = input.clone();
        dialog
            .confirm()
            .width(px(360.0))
            .title("New label")
            .child(v_form().child(name_field))
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Create label")
                    .cancel_text("Cancel"),
            )
            .on_ok(move |_, _, cx| {
                let name = create_input.read(cx).value().to_string();
                create_view
                    .update(cx, |notatus, cx| notatus.create_label(&name, cx))
                    .unwrap_or(true)
            })
    });
}

/// The label called `name`, ignoring case and surrounding space, since two
/// that differ only there would be mixed up.
fn label_named<'a>(labels: &'a [Label], name: &str) -> Option<&'a Label> {
    let name = name.trim().to_lowercase();
    labels
        .iter()
        .find(|label| label.name.trim().to_lowercase() == name)
}

impl NotatusWindow {
    /// Creates a label for the next shape. Returns whether it did: not when
    /// the name is empty or taken.
    fn create_label(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let name = name.trim();
        if name.is_empty() || label_named(&self.state.dataset().labels, name).is_some() {
            return false;
        }
        let label_id = add_colored_label(&mut self.state, name.to_string());
        self.left_dock = LeftDock::Labels;
        self.select_label(label_id, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_whatever_their_case_and_spacing() {
        let labels = [Label::new("Road sign")];

        assert!(label_named(&labels, " road SIGN ").is_some());
        assert!(label_named(&labels, "Road").is_none());
        assert!(label_named(&labels, "").is_none());
    }
}
