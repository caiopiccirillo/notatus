use gpui::prelude::*;
use gpui::{
    App, Bounds, Pixels, WindowBackgroundAppearance, WindowBounds, WindowOptions, px, size,
};
use gpui_component::{Root, TitleBar};
use std::cell::RefCell;
use std::rc::Rc;
use window::NotatusWindow;

mod actions;
mod assets;
mod autosave;
mod canvas;
mod catalog;
mod disk_changes;
mod dock;
mod edit_commands;
mod export_commands;
mod failures;
mod helpers;
mod label_commands;
mod label_picker;
mod leaving;
mod left_dock;
mod media_import;
mod media_navigation;
mod menus;
mod model_run;
mod new_label;
mod palette;
mod preferences;
mod project_commands;
mod project_session;
mod review_queue;
mod right_dock;
mod runner_settings;
mod shortcuts;
mod status_bar;
mod titlebar;
mod tools;
mod unsaved_projects;
mod user_files;
mod view_options;
mod window;

#[cfg(test)]
mod tests;

const DEFAULT_LABEL_COLOR: &str = "#2563eb";
const LABEL_COLORS: [&str; 8] = [
    "#2563eb", "#16a34a", "#dc2626", "#d97706", "#7c3aed", "#0891b2", "#db2777", "#4b5563",
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct CanvasImageLayout {
    fit_bounds: Bounds<Pixels>,
    image_bounds: Bounds<Pixels>,
}

type SharedImageLayout = Rc<RefCell<Option<CanvasImageLayout>>>;

/// Registers the components, key bindings, and menus. The app and its tests
/// both start here.
fn init(cx: &mut App) {
    gpui_component::init(cx);
    actions::bind_keys(cx);
    menus::install(cx);
}

pub fn launch_gpui() {
    gpui_platform::application()
        .with_assets(assets::AppAssets)
        .run(|cx: &mut App| {
            init(cx);

            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitleBar::title_bar_options()),
                    window_background: WindowBackgroundAppearance::Opaque,
                    window_min_size: Some(size(px(720.0), px(460.0))),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(|cx| {
                        cx.observe_window_appearance(
                            window,
                            |this: &mut NotatusWindow, window, cx| {
                                this.sync_theme(window, cx);
                            },
                        )
                        .detach();
                        let notatus = NotatusWindow::new(window, cx);
                        notatus.sync_theme(window, cx);
                        notatus.offer_leftover_project(cx);
                        notatus
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            );
            // Without its window the app would keep running with nothing to
            // close, so a window that fails to open ends it.
            cx.spawn(async move |cx| {
                let opened = window.await;
                cx.update(|cx| match opened {
                    Ok(_) => cx.activate(true),
                    Err(error) => {
                        tracing::error!(%error, "could not open the window");
                        cx.quit();
                    }
                });
            })
            .detach();
        });
}
