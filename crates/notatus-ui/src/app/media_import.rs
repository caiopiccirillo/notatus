//! Bringing images into the project, from a picker or dropped on the window.

use crate::app::helpers::plural;
use crate::app::window::{LeftDock, NotatusWindow};
use gpui::prelude::*;
use gpui::{App, AsyncApp, ExternalPaths, PathPromptOptions, SharedString, Window, div};
use gpui_component::ActiveTheme as _;
use notatus_core::{AssetLocation, ProjectId};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl NotatusWindow {
    fn apply_media_import(&mut self, imported: MediaImport) {
        let mut failed = imported.failures;
        let first_new = self.state.dataset().assets.len();
        // Collected once, so a large import does not rescan every asset for
        // every file.
        let mut known_paths: HashSet<String> = self
            .state
            .dataset()
            .assets
            .iter()
            .filter_map(|asset| match &asset.location {
                AssetLocation::LocalPath { path } => Some(path.clone()),
                _ => None,
            })
            .collect();

        let added = self.state.batch("Import media", |state| {
            let mut added = 0;
            for candidate in imported.candidates {
                let path = candidate.path.to_string_lossy().into_owned();
                if !known_paths.insert(path.clone()) {
                    failed.push(format!("{path}: already imported"));
                    continue;
                }

                match state.add_local_image_asset(path, candidate.width, candidate.height) {
                    Ok(_) => added += 1,
                    Err(error) => failed.push(error.to_string()),
                }
            }
            added
        });

        if added > 0 {
            // Start on the first imported item rather than the last.
            if let Some(first) = self.state.dataset().assets.get(first_new).map(|a| a.id) {
                let _ = self.state.select_asset(first);
            }
            self.tools.change_media();
            self.move_polygon_tool();
            self.canvas_image_layout.borrow_mut().take();
            self.left_dock = LeftDock::Media;
        }
        self.status_message = Some(media_import_summary(added, failed.len()));
    }
}

struct MediaImport {
    candidates: Vec<MediaCandidate>,
    failures: Vec<String>,
}

struct MediaCandidate {
    path: PathBuf,
    width: u32,
    height: u32,
}

/// What the picker asks for.
#[derive(Clone, Copy)]
enum ImportSource {
    Files,
    Folders,
}

pub(super) fn open_media_picker(
    view: gpui::WeakEntity<NotatusWindow>,
    _window: &mut Window,
    cx: &mut App,
) {
    pick_and_import(view, ImportSource::Files, cx);
}

pub(super) fn open_folder_picker(
    view: gpui::WeakEntity<NotatusWindow>,
    _window: &mut Window,
    cx: &mut App,
) {
    pick_and_import(view, ImportSource::Folders, cx);
}

fn pick_and_import(view: gpui::WeakEntity<NotatusWindow>, source: ImportSource, cx: &mut App) {
    let picking = view.update(cx, |notatus, cx| {
        notatus.status_message = Some(
            match source {
                ImportSource::Files => "Waiting for media selection",
                ImportSource::Folders => "Waiting for folder selection",
            }
            .to_string(),
        );
        cx.notify();
        notatus.state.dataset().manifest.project.id
    });
    let Ok(project) = picking else {
        return;
    };

    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: matches!(source, ImportSource::Files),
        directories: matches!(source, ImportSource::Folders),
        multiple: true,
        prompt: Some(SharedString::from(match source {
            ImportSource::Files => "Import media",
            ImportSource::Folders => "Import folder",
        })),
    });

    cx.spawn(async move |cx| match paths.await {
        Ok(Ok(Some(paths))) => import_paths(view, project, paths, cx).await,
        Ok(Ok(None)) => {
            let _ = view.update(cx, |window, cx| {
                window.status_message = Some("Media import cancelled".to_string());
                cx.notify();
            });
        }
        Ok(Err(error)) => {
            let _ = view.update(cx, |window, cx| {
                window.status_message = Some(format!("Media picker failed: {error}"));
                cx.notify();
            });
        }
        Err(_) => {
            let _ = view.update(cx, |window, cx| {
                window.status_message = Some("Media picker closed unexpectedly".to_string());
                cx.notify();
            });
        }
    })
    .detach();
}

/// Imports files and folders dropped on the window while `project` is open.
pub(super) fn import_dropped(
    view: gpui::WeakEntity<NotatusWindow>,
    project: ProjectId,
    paths: Vec<PathBuf>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| import_paths(view, project, paths, cx).await)
        .detach();
}

/// Imports image files as they are, and every image found in folders, unless
/// `project` was closed before they were read.
async fn import_paths(
    view: gpui::WeakEntity<NotatusWindow>,
    project: ProjectId,
    paths: Vec<PathBuf>,
    cx: &mut AsyncApp,
) {
    // Searching folders and reading every file's header can take a while for
    // large selections, so it runs off the UI thread.
    let imported = cx
        .background_executor()
        .spawn(async move {
            let (folders, mut files): (Vec<_>, Vec<_>) =
                paths.into_iter().partition(|path| path.is_dir());
            files.extend(images_in_folders(&folders));
            inspect_media_paths(files)
        })
        .await;
    let _ = view.update(cx, |window, cx| {
        if window.state.dataset().manifest.project.id == project {
            window.apply_media_import(imported);
        } else {
            window.status_message =
                Some("Another project was opened, so nothing was imported".to_string());
        }
        cx.notify();
    });
}

/// Covers the window while files are dragged over it, to say what dropping
/// them does.
pub(super) fn drop_hint(cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors;
    div()
        .absolute()
        .inset_0()
        .invisible()
        .drag_over::<ExternalPaths>(|style, _, _, _| style.visible())
        .flex()
        .items_center()
        .justify_center()
        .border_2()
        .border_color(colors.primary)
        .bg(colors.background.opacity(0.8))
        .child("Drop images or folders to import them")
}

/// File extensions treated as images when searching folders.
const IMAGE_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "gif", "webp", "tif", "tiff"];

/// Every image under `folders`, in path order. Hidden files and folders,
/// such as `.git` or a project's `.notatus-recovery`, are skipped, and
/// symlinked folders are not entered, so a link cannot loop the search.
fn images_in_folders(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut images = Vec::new();
    let mut pending: Vec<PathBuf> = folders.to_vec();
    while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if (kind.is_file() || kind.is_symlink() && path.is_file())
                && is_image_path(&path)
            {
                images.push(path);
            }
        }
    }
    images.sort();
    images
}

fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn inspect_media_paths(paths: Vec<PathBuf>) -> MediaImport {
    let mut candidates = Vec::new();
    let mut failures = Vec::new();

    for path in paths {
        match displayed_dimensions(&path) {
            Ok((width, height)) => candidates.push(MediaCandidate {
                path,
                width,
                height,
            }),
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }

    MediaImport {
        candidates,
        failures,
    }
}

/// The image's size as it is shown: after the rotation its EXIF orientation
/// asks for, which the canvas applies when drawing it and which OpenCV and
/// Ultralytics apply when training. Only the header is read.
fn displayed_dimensions(path: &Path) -> image::ImageResult<(u32, u32)> {
    use image::ImageDecoder as _;
    use image::metadata::Orientation;

    let mut decoder = image::ImageReader::open(path)?.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let quarter_turn = matches!(
        decoder.orientation()?,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(if quarter_turn {
        (height, width)
    } else {
        (width, height)
    })
}

fn media_import_summary(added: usize, failed: usize) -> String {
    match (added, failed) {
        (0, 0) => "No images found".to_string(),
        (0, failed) => format!("Skipped {failed} unsupported file{}", plural(failed)),
        (added, 0) => format!("Imported {added} media item{}", plural(added)),
        (added, failed) => {
            format!(
                "Imported {added} media item{}; skipped {failed}",
                plural(added)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::support::open_test_window;
    use gpui::TestAppContext;

    /// A JPEG of `width`x`height` stored pixels whose EXIF orientation says
    /// to rotate it a quarter turn clockwise, as phone cameras write them.
    fn sideways_jpeg(path: &Path, width: u32, height: u32) {
        let mut encoded = Vec::new();
        image::RgbImage::new(width, height)
            .write_to(
                &mut std::io::Cursor::new(&mut encoded),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        // APP1 Exif segment: little-endian TIFF header and one IFD entry,
        // Orientation (0x0112) = 6, "rotate 90 clockwise".
        let exif: &[u8] = &[
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2A, 0x00, 0x08,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let mut bytes = encoded[..2].to_vec();
        bytes.extend_from_slice(exif);
        bytes.extend_from_slice(&encoded[2..]);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn folder_search_finds_images_in_path_order() {
        let root = tempfile::tempdir().unwrap();
        let path = |relative: &str| root.path().join(relative);
        for relative in [
            "b/2.JPG",
            "b/1.png",
            "a.webp",
            "notes.txt",
            "deep/er/x.tiff",
            ".hidden/skip.png",
            ".skip.png",
        ] {
            std::fs::create_dir_all(path(relative).parent().unwrap()).unwrap();
            std::fs::write(path(relative), b"").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path(), path("b/loop")).unwrap();

        let found = images_in_folders(&[root.path().to_path_buf()]);

        assert_eq!(
            found,
            ["a.webp", "b/1.png", "b/2.JPG", "deep/er/x.tiff"].map(path)
        );
    }

    #[test]
    fn sideways_photos_use_their_displayed_size() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("phone.jpg");
        sideways_jpeg(&photo, 8, 4);

        assert_eq!(displayed_dimensions(&photo).unwrap(), (4, 8));
        assert_eq!(image::image_dimensions(&photo).unwrap(), (8, 4), "raw size");
    }

    #[gpui::test]
    fn import_reads_sizes_and_skips_files_already_in_the_project(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let wide = dir.path().join("wide.png");
        let tall = dir.path().join("tall.png");
        let text = dir.path().join("notes.txt");
        image::RgbImage::new(6, 2).save(&wide).unwrap();
        image::RgbImage::new(2, 6).save(&tall).unwrap();
        std::fs::write(&text, "not an image").unwrap();
        let (_, view) = open_test_window(cx);

        view.update(cx, |notatus, _| {
            // The same file twice in one selection is imported once.
            notatus.apply_media_import(inspect_media_paths(vec![
                wide.clone(),
                wide.clone(),
                text.clone(),
            ]));
            assert_eq!(notatus.state.dataset().assets.len(), 1);
            let asset = &notatus.state.dataset().assets[0];
            assert_eq!((asset.dimensions.width, asset.dimensions.height), (6, 2));
            assert_eq!(
                notatus.status_message.as_deref(),
                Some("Imported 1 media item; skipped 2")
            );

            notatus.apply_media_import(inspect_media_paths(vec![wide.clone(), tall.clone()]));
            assert_eq!(notatus.state.dataset().assets.len(), 2);
            assert_eq!(
                notatus.status_message.as_deref(),
                Some("Imported 1 media item; skipped 1")
            );
        });
    }

    #[gpui::test]
    fn dropping_files_and_folders_on_the_window_imports_them(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let loose = dir.path().join("loose.png");
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        image::RgbImage::new(6, 2).save(&loose).unwrap();
        image::RgbImage::new(2, 6)
            .save(folder.join("inside.png"))
            .unwrap();
        std::fs::write(folder.join("notes.txt"), "not an image").unwrap();
        let (window, view) = open_test_window(cx);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        // Over a dock: the whole window takes the drop.
        let position = gpui::point(gpui::px(40.0), gpui::px(300.0));

        cx.simulate_event(gpui::FileDropEvent::Entered {
            position,
            paths: gpui::ExternalPaths([loose, folder].into_iter().collect()),
        });
        cx.simulate_event(gpui::FileDropEvent::Submit { position });
        cx.run_until_parked();

        view.read_with(&cx, |notatus, _| {
            assert_eq!(notatus.state.dataset().assets.len(), 2);
            assert_eq!(
                notatus.status_message.as_deref(),
                Some("Imported 2 media items")
            );
        });
    }
}
