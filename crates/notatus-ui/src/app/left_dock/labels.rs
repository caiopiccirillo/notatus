use crate::app::actions::{self, NewLabel};
use crate::app::helpers::{
    annotation_count_label, hex_color, label_color_button, label_key_hint, label_swatch, plural,
    record_element_id, sidebar_count,
};
use crate::app::window::NotatusWindow;
use crate::app::{DEFAULT_LABEL_COLOR, LABEL_COLORS};
use gpui::prelude::*;
use gpui::{Action as _, App, Context, FontWeight, IntoElement, Role, Window, div, px};
use gpui_component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_component::color_picker::ColorPicker;
use gpui_component::dialog::DialogButtonProps;
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{Icon, IconName, Sizable as _, ThemeColor, WindowExt as _};
use notatus_core::LabelId;

#[derive(Clone)]
struct LabelMenuContext {
    label_id: LabelId,
    label_name: String,
    label_color: Option<String>,
    annotation_count: usize,
    /// The label's position in the project, for its number key.
    slot: usize,
    view: gpui::WeakEntity<NotatusWindow>,
}

/// The add button, at the end of the dock's tab bar.
pub(super) fn labels_actions() -> impl IntoElement {
    Button::new("labels-add")
        .small()
        .ghost()
        .icon(Icon::new(IconName::Plus))
        .tooltip_with_action("New label", &NewLabel, Some(actions::CONTEXT))
        .on_click(|_, window, cx| window.dispatch_action(NewLabel.boxed_clone(), cx))
}

pub(super) fn labels_content(
    window: &NotatusWindow,
    view: gpui::WeakEntity<NotatusWindow>,
    colors: ThemeColor,
) -> impl IntoElement {
    if window.state.dataset().labels.is_empty() {
        return div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .p_4()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child("Add labels now, or draw a box to create one")
            .child(
                Button::new("labels-empty-add")
                    .small()
                    .icon(Icon::new(IconName::Plus))
                    .label("Add label")
                    .on_click(|_, window, cx| window.dispatch_action(NewLabel.boxed_clone(), cx)),
            )
            .into_any_element();
    }
    div()
        .size_full()
        .overflow_y_scrollbar()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .children(label_rows(window, view, colors))
        .into_any_element()
}

fn label_rows(
    window: &NotatusWindow,
    view: gpui::WeakEntity<NotatusWindow>,
    colors: ThemeColor,
) -> Vec<gpui::AnyElement> {
    let index = window.state.index();
    window
        .state
        .dataset()
        .labels
        .iter()
        .enumerate()
        .map(|(slot, label)| {
            label_row(
                LabelMenuContext {
                    label_id: label.id,
                    label_name: label.name.clone(),
                    label_color: label.color.clone(),
                    annotation_count: index.label_annotation_count(label.id),
                    slot,
                    view: view.clone(),
                },
                window.state.selected_label() == Some(label.id),
                colors,
            )
            .into_any_element()
        })
        .collect()
}

/// Number key, swatch, name, and count, like the other label lists; the menu at the
/// end and on right click.
fn label_row(label: LabelMenuContext, selected: bool, colors: ThemeColor) -> impl IntoElement {
    let label_id = label.label_id;
    let uuid = label_id.as_uuid().as_u128();
    let debug_name = label.label_name.clone();
    let select_view = label.view.clone();
    let row_menu = label.clone();
    let button_menu = label.clone();

    div()
        .id(record_element_id("label-row", uuid))
        .role(Role::ListItem)
        .aria_label(format!(
            "{}, {}",
            label.label_name,
            annotation_count_label(label.annotation_count)
        ))
        .aria_selected(selected)
        .debug_selector(move || format!("label-row-{debug_name}"))
        .w_full()
        .h(px(36.0))
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .px_2()
        .text_sm()
        .text_color(colors.foreground)
        .hover(move |row| row.bg(colors.list_hover))
        .when(selected, |row| {
            row.bg(colors.list_active).font_weight(FontWeight::MEDIUM)
        })
        .on_click(move |_, _, cx| {
            let _ = select_view.update(cx, |notatus, cx| {
                notatus.choose_label(label_id, cx);
            });
        })
        // First, away from the count, so the two numbers cannot be confused.
        .child(
            div()
                .flex_none()
                .w(px(20.0))
                .children(label_key_hint(label.slot)),
        )
        .child(label_swatch(
            label.label_color.as_deref().unwrap_or(DEFAULT_LABEL_COLOR),
            false,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(label.label_name.clone()),
        )
        .child(sidebar_count(label.annotation_count.to_string()))
        .child(
            Button::new(record_element_id("label-menu", uuid))
                .small()
                .ghost()
                .icon(Icon::new(IconName::Ellipsis))
                .accessibility_label(format!("Options for {}", label.label_name))
                .tooltip("Label options")
                .on_click(|_, _, cx| cx.stop_propagation())
                .dropdown_menu(move |menu, window, cx| {
                    label_menu(menu, button_menu.clone(), window, cx)
                }),
        )
        .context_menu(move |menu, window, cx| label_menu(menu, row_menu.clone(), window, cx))
}

fn label_menu(
    menu: PopupMenu,
    context: LabelMenuContext,
    _: &mut Window,
    _: &mut Context<PopupMenu>,
) -> PopupMenu {
    let LabelMenuContext {
        label_id,
        label_color,
        view,
        ..
    } = context;
    let rename_view = view.clone();
    let custom_color_view = view.clone();
    let remove_view = view.clone();
    let selected_color = label_color
        .as_deref()
        .unwrap_or(DEFAULT_LABEL_COLOR)
        .to_string();

    menu.item(
        PopupMenuItem::new("Rename")
            .icon(Icon::new(IconName::ALargeSmall))
            .on_click(move |_, window, cx| {
                open_label_rename_dialog(rename_view.clone(), label_id, window, cx);
            }),
    )
    .item(PopupMenuItem::separator())
    .item(PopupMenuItem::label("Color"))
    .item(PopupMenuItem::element(move |_, _| {
        label_color_palette(label_id, selected_color.clone(), view.clone())
    }))
    .item(
        PopupMenuItem::new("Custom color...")
            .icon(Icon::new(IconName::Palette))
            .on_click(move |_, window, cx| {
                open_label_color_dialog(custom_color_view.clone(), label_id, window, cx);
            }),
    )
    .item(PopupMenuItem::separator())
    .item(
        PopupMenuItem::new("Remove label")
            .icon(Icon::new(IconName::Delete))
            .on_click(move |_, window, cx| {
                remove_label_or_confirm(remove_view.clone(), label_id, window, cx);
            }),
    )
}

fn label_color_palette(
    label_id: LabelId,
    selected_color: String,
    view: gpui::WeakEntity<NotatusWindow>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .children(LABEL_COLORS.iter().enumerate().map(|(color_ix, color)| {
            label_color_button(
                color_ix,
                color,
                color == &selected_color,
                label_id,
                view.clone(),
            )
        }))
}

fn open_label_rename_dialog(
    view: gpui::WeakEntity<NotatusWindow>,
    label_id: LabelId,
    window: &mut Window,
    cx: &mut App,
) {
    let input = view
        .update(cx, |notatus, cx| {
            notatus.prepare_label_rename(label_id, window, cx);
            notatus.label_name_input.clone()
        })
        .ok();

    let Some(input) = input else {
        return;
    };

    window.open_alert_dialog(cx, move |dialog, _, _| {
        dialog
            .width(px(360.0))
            .title("Rename label")
            .child(Input::new(&input).aria_label("Name").small().w_full())
            .button_props(DialogButtonProps::default().ok_text("Done"))
    });
}

fn open_label_color_dialog(
    view: gpui::WeakEntity<NotatusWindow>,
    label_id: LabelId,
    window: &mut Window,
    cx: &mut App,
) {
    let picker = view
        .update(cx, |notatus, cx| {
            notatus.prepare_label_color_picker(label_id, window, cx);
            notatus.label_color_picker.clone()
        })
        .ok();

    let Some(picker) = picker else {
        return;
    };

    window.open_alert_dialog(cx, move |dialog, _, _| {
        dialog
            .width(px(360.0))
            .title("Label color")
            .child(
                ColorPicker::new(&picker)
                    .featured_colors(default_label_colors())
                    .label("Custom color"),
            )
            .button_props(DialogButtonProps::default().ok_text("Done"))
    });
}

fn default_label_colors() -> Vec<gpui::Hsla> {
    LABEL_COLORS.iter().map(|color| hex_color(color)).collect()
}

/// Removes a label nothing uses, and asks first when records go with it.
fn remove_label_or_confirm(
    view: gpui::WeakEntity<NotatusWindow>,
    label_id: LabelId,
    window: &mut Window,
    cx: &mut App,
) {
    // Counted now rather than when the menu opened, so it is never stale.
    let question = view
        .update(cx, |notatus, _| {
            let index = notatus.state.index();
            removal_question(
                &notatus.state.dataset().label_by_id(label_id)?.name,
                index.label_annotation_count(label_id),
                index.label_classification_count(label_id),
            )
        })
        .ok()
        .flatten();
    let Some(question) = question else {
        let _ = view.update(cx, |notatus, cx| {
            notatus.remove_label(label_id, cx);
        });
        return;
    };

    window.open_alert_dialog(cx, move |dialog, _, _| {
        let remove_view = view.clone();
        dialog
            .confirm()
            .title("Remove label?")
            .child(question.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Remove label")
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Cancel"),
            )
            .on_ok(move |_, _, cx| {
                let _ = remove_view.update(cx, |notatus, cx| {
                    notatus.remove_label(label_id, cx);
                });
                true
            })
    });
}

/// What removing a label takes with it, or `None` when nothing uses it.
fn removal_question(name: &str, annotations: usize, image_labels: usize) -> Option<String> {
    let annotations = (annotations > 0).then(|| annotation_count_label(annotations));
    let image_labels =
        (image_labels > 0).then(|| format!("{image_labels} image label{}", plural(image_labels)));
    let removed = match (annotations, image_labels) {
        (Some(annotations), Some(image_labels)) => format!("{annotations} and {image_labels}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => return None,
    };
    Some(format!("Removing \"{name}\" also removes {removed}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::support::{open_test_window, press_keys};
    use gpui::{AnyWindowHandle, Entity, TestAppContext};

    #[test]
    fn the_question_names_everything_that_goes() {
        let question = |annotations, image_labels| {
            removal_question("Car", annotations, image_labels).unwrap_or_default()
        };

        assert_eq!(question(0, 0), "");
        assert_eq!(
            question(2, 0),
            "Removing \"Car\" also removes 2 annotations."
        );
        assert_eq!(
            question(0, 1),
            "Removing \"Car\" also removes 1 image label."
        );
        assert_eq!(
            question(1, 3),
            "Removing \"Car\" also removes 1 annotation and 3 image labels."
        );
    }

    #[gpui::test]
    fn removing_a_label_only_images_carry_asks_first(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = view.update(cx, |notatus, _| {
            let label = notatus.state.add_label("Outdoor");
            let asset = notatus
                .state
                .add_local_image_asset("/tmp/notatus-test.png", 100, 100)
                .unwrap();
            notatus
                .state
                .toggle_image_classification(asset, label)
                .unwrap();
            label
        });

        let asked = cx
            .update_window(window.into(), |_, window, cx| {
                remove_label_or_confirm(view.downgrade(), label, window, cx);
                window.has_active_dialog(cx)
            })
            .unwrap();

        assert!(asked);
        view.read_with(cx, |notatus, _| {
            assert_eq!(notatus.state.dataset().labels.len(), 1);
        });
    }

    fn has_dialog(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    }

    fn label_names(view: &Entity<NotatusWindow>, cx: &TestAppContext) -> Vec<String> {
        view.read_with(cx, |notatus, _| {
            let labels = &notatus.state.dataset().labels;
            labels.iter().map(|label| label.name.clone()).collect()
        })
    }

    /// A label two annotations use, so removing it asks first.
    fn seed_used_label(view: &Entity<NotatusWindow>, cx: &mut TestAppContext) -> LabelId {
        view.update(cx, |notatus, _| {
            let label = notatus.state.add_label("Car");
            let asset = notatus
                .state
                .add_local_image_asset("/tmp/notatus-test.png", 100, 100)
                .unwrap();
            for x in [10.0, 40.0] {
                let bbox = notatus_core::BoundingBox::from_xywh(x, 10.0, 20.0, 20.0).unwrap();
                notatus
                    .state
                    .add_human_bbox(asset, label, bbox, None)
                    .unwrap();
            }
            label
        })
    }

    fn open(
        window: AnyWindowHandle,
        view: &Entity<NotatusWindow>,
        label: LabelId,
        opener: fn(gpui::WeakEntity<NotatusWindow>, LabelId, &mut Window, &mut App),
        cx: &mut TestAppContext,
    ) {
        let view = view.downgrade();
        cx.update_window(window, |_, window, cx| opener(view, label, window, cx))
            .unwrap();
        cx.run_until_parked();
        assert!(has_dialog(window, cx));
    }

    #[gpui::test]
    fn enter_keeps_a_label_that_is_in_use(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, remove_label_or_confirm, cx);

        press_keys(window.into(), "enter", cx);

        assert!(!has_dialog(window.into(), cx));
        assert_eq!(label_names(&view, cx), ["Car"]);
    }

    #[gpui::test]
    fn removing_a_label_in_use_is_one_tab_away(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, remove_label_or_confirm, cx);

        press_keys(window.into(), "tab enter", cx);

        assert!(!has_dialog(window.into(), cx));
        assert!(label_names(&view, cx).is_empty());
    }

    #[gpui::test]
    fn escape_keeps_a_label_that_is_in_use(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, remove_label_or_confirm, cx);

        press_keys(window.into(), "escape", cx);

        assert!(!has_dialog(window.into(), cx));
        assert_eq!(label_names(&view, cx), ["Car"]);
    }

    #[gpui::test]
    fn a_label_is_renamed_from_the_keyboard(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, open_label_rename_dialog, cx);

        press_keys(window.into(), "secondary-a", cx);
        cx.simulate_input(window.into(), "Truck");
        press_keys(window.into(), "enter", cx);

        assert!(!has_dialog(window.into(), cx));
        assert_eq!(label_names(&view, cx), ["Truck"]);
    }

    #[gpui::test]
    fn escape_closes_the_rename_dialog(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, open_label_rename_dialog, cx);

        press_keys(window.into(), "escape", cx);

        assert!(!has_dialog(window.into(), cx));
        assert_eq!(label_names(&view, cx), ["Car"]);
    }

    #[gpui::test]
    fn escape_closes_the_color_dialog(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, open_label_color_dialog, cx);

        press_keys(window.into(), "escape", cx);

        assert!(!has_dialog(window.into(), cx));
    }

    #[gpui::test]
    fn enter_opens_the_color_picker(cx: &mut TestAppContext) {
        let (window, view) = open_test_window(cx);
        let label = seed_used_label(&view, cx);
        open(window.into(), &view, label, open_label_color_dialog, cx);

        // The picker is the dialog's one control, and focus starts on it.
        press_keys(window.into(), "enter", cx);

        assert!(has_dialog(window.into(), cx));
        view.read_with(cx, |notatus, cx| {
            assert!(notatus.label_color_picker.read(cx).is_open())
        });
    }
}
