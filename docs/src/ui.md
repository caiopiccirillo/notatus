# Desktop UI

The UI implementation lives in `crates/notatus-ui`.

The crate has two layers:

- `state`: `UiState`, which is renderer-independent and testable.
- `app`: the GPUI application, compiled by default through the `gpui-ui`
  feature.

## UI State

`UiState` wraps the canonical `Dataset` and tracks UI-specific state:

- active annotation tool (Select, Draw Box, Draw Polygon)
- selected media, annotation, and label (the label new shapes get)
- undo and redo history
- the revision last saved, from which `is_dirty()` follows

Its fields are private and read through accessors such as `dataset()` and
`selected_asset()`. Every change is a method that validates it, records an
undo step, and moves to a new revision, so autosave and the close guard see
every edit. `batch` groups several changes into one undo step.

Methods write to the dataset only through a `Change` (`change.rs`), which adds,
removes, and updates records and logs each write, with the records it touched,
in the step's `Patch`. Undo replays the patch backwards and redo forwards, so a
step costs the records it changed, not a copy of the project: a review
decision holds one annotation before and after, a fifty-move drag folds into
one such pair, and removing a label holds the annotations it took, restored in
place in one pass.

The methods are grouped by file under `src/state/`:

- `labels.rs`: create, rename, recolor, and remove labels
- `media.rs`: import, select, remove, and finish media, and step between media
- `annotations.rs`: draw boxes and polygons, select, relabel, move, and remove
  annotations, and step between them
- `review.rs`: review states, the review queue and its filter, and applying
  model suggestions
- `classifications.rs`: tag whole images with labels
- `change.rs`: the only writer of the dataset, and the patches undo replays
- `history.rs`: the undo stack and edit coalescing for drags and typing
- `index.rs`: per-media annotations, per-label counts, and the review queue's
  length, built in one pass and cached until the revision or the review filter
  changes, so a frame drawn while dragging does not walk every annotation

`UiState` always mutates the canonical dataset. It does not define a separate
annotation schema.

## GPUI App

The native desktop app runs by default:

```sh
cargo run -p notatus-ui
```

The `gpui-ui` feature enables `gpui`, `gpui_platform`, `gpui-component`,
`gpui-kit-assets` (Lucide icons), and `image` (reading image sizes on import).

`NotatusWindow` (`app/window.rs`) is the one view; its behavior is split into
modules under `src/app/` by feature. Each module imports what it uses by
name, with sibling modules spelled `crate::app::…`, so its dependencies show at
the top of the file:

- `catalog.rs`: every command's name, icon, and group
- `actions.rs`: actions, key bindings, and which method each action runs
- `edit_commands.rs`: undo, selection, relabeling, and deleting annotations
- `label_commands.rs`, `new_label.rs`: creating, choosing, and removing labels
- `media_navigation.rs`: moving between media and marking them done
- `palette.rs`, `shortcuts.rs`: the command palette and the shortcut sheet
- `failures.rs`: failures shown as notifications that stay until dismissed
- `autosave.rs`, `project_commands.rs`, `project_session.rs`: saving and
  opening projects
- `disk_changes.rs`: asking which version to keep when the project files changed
  on disk
- `unsaved_projects.rs`: copies of projects without a folder, and offering them
  after a crash
- `leaving.rs`: keeping the work before the window closes or another project
  replaces this one
- `media_import.rs`: importing files and folders
- `model_run.rs`, `runner_settings.rs`: running models and remembering each
  project's runner
- `preferences.rs`, `user_files.rs`: what the app remembers about how someone
  likes it, in the user's config folder
- `review_queue.rs`: accepting and rejecting, stepping through the queue across
  media, and the queue's filter
- `export_commands/`: the export dialog and writing exports
- `canvas/`: drawing the image and overlays, hit testing, mouse gestures, and
  the cache that frees images shown long ago (`recent_images.rs`)
- `tools/`: tool definitions, in-progress drawing state, and the toolbar
- `menus.rs`: the application menus
- `dock.rs`, `left_dock/`, `right_dock/`, `status_bar.rs`, `titlebar.rs`,
  `label_picker.rs`: the panels around the canvas
- `view_options.rs`: zoom, fit, theme, and what the canvas shows
- `assets.rs`: icons beyond the default set
- `tests/`: tests that open the real window in GPUI's test platform

## Window Chrome

The shell uses `gpui-component::TitleBar`. It holds the application menus
(File, Edit, View, Annotate, Review, Model, Help) on the left, and the project
name and save state on the right, the one place the save state is shown. The
menus are gpui `Menu`s of actions: macOS shows them in its own menu bar, and
Linux and Windows draw them with `gpui-component::menu::AppMenuBar`. Each item
shows the key bound to its action. The catalog says what each command needs (a
current media, a selection, annotations to review, a running model, a step to undo)
and which toggle it shows; the window rebuilds the menus whenever that changes,
so items that cannot run are greyed out and toggles that are on are ticked. On
Linux the window may draw its own
title bar; its close button goes through the same check as a compositor close
request: pending changes are saved first, and a project never saved to a
folder asks before it is discarded.

## Workflow Navigation

Each dock has a tab bar naming its views, with the current view's buttons at
its end: the left dock switches between Media and Labels, and the right dock
between Annotations and Details. Nothing has to happen in a fixed order:
media can be imported before labels exist, and drawing without a label creates
one.

Project persistence uses `notatus-storage::LocalProjectStore` through the
autosave pipeline described in [Storage](storage.md). A project can be unsaved
in memory or backed by a local folder.

## Preferences

The theme, how the canvas is shown, and the last eight project folders are kept
in `notatus/preferences.json` in the user's config folder, next to the model
runners, and never in a project. The theme follows the system until someone
picks the other one, and follows it again once they switch back. Hidden
annotations always come back on the next launch. Recent projects are offered
on the empty canvas, under File, and in the command palette; opening one whose
folder is gone takes it off the list.

## Status Bar

The status bar keeps the media navigation centered under the canvas: previous
and next, the media's position, how many are done as a number and a bar, and
marking the media done. "Done & next", which finishes an image and opens the
next one, is the main button. Annotation and review counts stay in the Annotations tab. Its left
side shows the last command's feedback; its right side shows a running model's
progress, with a stop button, and the zoom level, which fits the image when
clicked.

## Keyboard

The annotation loop is keyboard-driven. Every command is named and grouped
once, in `catalog.rs`; the menus, the shortcut sheet, and the command palette
are built from that list, and each shows the key bound to the command's action
in `actions.rs`, so none of them can drift from the others or from the
bindings. `?` opens the sheet, grouped like the menus and listing the commands
that have a key. Ctrl+K opens the palette, which leads with the annotation
commands, lists only the commands that can run now, ticks toggles that are on,
says what Undo and Redo will undo or redo, and adds a row per label and per
media.

Tab moves between the controls, where the bare keys keep working, and Esc
returns to the canvas. A and D (or
Left and Right) step through media, W and S (or Up and Down) through the
annotations on the current one.

Every control has a name for screen readers: its label, or for an icon button
its tooltip. A test fails when one is added without.

Modifier shortcuts are bound with gpui's `secondary` modifier, which is Cmd on
macOS and Ctrl elsewhere; these docs write them with Ctrl.

Commands that open pickers or dialogs (new, open, save, import, export) are
deferred out of their action listener with `run_outside_update`, because they
update the window through a weak handle and gpui panics on a nested update.

## Media Import

Import images (Ctrl+I) picks image files. Import folder (Ctrl+Shift+I) searches
the chosen folders recursively for JPEG, PNG, BMP, GIF, WebP, and TIFF files,
skipping hidden files and folders and not entering symlinked folders. Files and
folders dropped anywhere on the window are imported the same way. All read
image sizes off the UI thread, recording the size after EXIF orientation so
rotated phone photos match what the canvas shows. Files already in the project
are skipped and reported in the status message.

## Left Docks

- Media, the default: the media list, with import buttons in the tab bar
- Labels: the label list, with an add button in the tab bar that asks for the
  new label's name and refuses one already taken

The media list is gpui-component's virtualized `List`, so only the rows on
screen are built, however large the project. A search field above it matches
names and folders, and the filter button narrows it to media not done, done,
or with annotations to review. Each row starts with a green check when the media is
done or a hollow circle when it is not, then its name and annotation count,
after a blue dot while any wait for review; hovering the count gives both
numbers. The list marks the current media
and scrolls to it when it changes. Removing media, which also removes its
annotations, is in the row's right-click menu.

Choosing a label applies it to the selected shape, or with none selected, to
the next shape drawn. Clicking a label here, picking one in the toolbar, and
pressing its number key all work this way. Shapes stay selected after they are
drawn, so Esc comes first when the choice is for the next one; the status bar
says so whenever a shape's label changes.

Label rows show the number key that chooses the label, for the first nine, then
the color swatch, the name, and the annotation count; renaming, recoloring, and
removing are in the row's options and right-click menus.

## Canvas Area

The center panel shows the selected image with GPUI's `img` element, fitted to
the canvas, which fills the whole panel; S3 media is not previewed yet. A
`gpui-component::toolbar::Toolbar` floats over its corner: the tools as one
group, the active label, display options, the model, and fit. Tooltips show
the keys bound to each command's action. Tool metadata and interaction state
live in the app layer, and completed changes go through `UiState`.

- Box (B) draws on empty space and moves or resizes existing boxes; Alt always
  draws. Drags shorter than four screen pixels are treated as clicks, which
  neither draw a box nor change one. The middle of a box always moves it, even
  when it is smaller than its resize handles.
- Polygon (P) adds a point per click. Enter, a click on the first point, or a
  double-click closes the shape; Backspace and undo take back the last point,
  and redo puts it back. A polygon left half drawn for another tool or image
  is kept until the project closes, and goes on when you come back to it.
- Select (V) selects, moves, and resizes without drawing, and pans on empty
  space.
- Dragging with the middle button, or with Space held, pans in every tool.
- Two fingers on a trackpad pan, and pinching zooms, as does Ctrl with two
  fingers. X11 reports trackpads as wheels, so there two fingers zoom.
- Scrolling the wheel up zooms in on the pointer, up to 32 times the fit-to-view
  size; F or a double-click fits the image again, and Ctrl+1 shows one image
  pixel per screen pixel, which the status bar calls 100%. A fitted image stays
  clear of the toolbar.

Every drag also ends when the button is released outside the canvas, so a box
dragged past the edge is created at the edge and a move stays one undo step.

## Model Suggestions

Ctrl+R runs the project's model runner on the current image and Ctrl+Shift+R
on every unfinished image; the sparkle button in the canvas toolbar does the
former. Suggestions arrive with a dashed outline, which any shape waiting for
review has, and tags that show the model's confidence,
ready for the Y/X review keys. See [Pre-Annotation](inference.md).

## Review Queue

The review queue is every annotation that waits for review: media in list
order, and each media's annotations in the order they were made. By default
only model suggestions wait. Shapes a person draws count right away, so their
rows show no review state and no accept and reject buttons. N goes to the next
one to review and Shift+N to the previous one, moving to its media, wrapping around at the end.
With no annotation selected, the queue starts at the current media.

Y and X review the selected annotation, or the first one waiting when none is
selected, and move to the next one on the same media. When none is left there, the app stays on the image and the status bar
says so, so moving on is a choice: N goes on to the next media with any.

In teams where a second person checks the work, turn on "Second check" in the
Details dock or Review → Second check for drawn shapes. Shapes people drew or
imported then wait for review too, those already in the project included, and
exports hold their media back until someone has reviewed them. The choice is saved with the
project. Notatus does not know who is at the keyboard, so it cannot tell
whether the reviewer is someone else.

The "To review" section of the Annotations dock shows how many are left,
with previous and next buttons and two filters: one label, and model
suggestions below a confidence (90%, 75%, 50%, or 25%), which leaves out shapes
a person drew. The filter also limits which one Y and X move to. It lasts for
the session and resets when another project opens.

## Right Docks

- Annotations, the default: the review queue, then the selected media's image
  labels, shown as tags in their label's color that can be removed, and its
  objects. Each object row shows its label, which opens a menu to change it,
  its shape and review state, and accept and reject toggles. Y accepts, X
  rejects, and U resets the selected annotation; accepting or rejecting moves
  to the next one to review on the same media.
- Details: the project's name, location, and creation date, the dataset's
  totals, and the selected media's metadata.

## Layout

The main workspace uses `gpui-component` resizable panels:

- left dock panel
- center canvas
- right dock panel
- status bar

The panel group stores its state by element ID, so resizing is handled by the
component library.
