# Storage

The storage implementation lives in `crates/notatus-storage`.

## Store Trait

Storage backends implement:

```rust
pub trait ProjectStore {
    fn load_dataset(&self) -> Result<Dataset, StorageError>;
    fn save_dataset(&self, dataset: &Dataset) -> Result<(), StorageError>;
}
```

This keeps the UI and future remote backends independent from the persistence
mechanism.

## Local Project Store

`LocalProjectStore` stores a project in a directory.

Project layout:

```text
project-root/
  notatus.project.json
  labels.json
  assets.jsonl
  annotations.jsonl
  classifications.jsonl
  .notatus-recovery/      # copies made before a repair or a reload
```

## File Responsibilities

### `notatus.project.json`

Stores the project manifest:

- schema version
- project metadata

### `labels.json`

Stores all labels as a pretty-printed JSON array.

### `assets.jsonl`

Stores one asset record per line.

Media inside the project folder is stored with a path relative to it, using
`/` between folders, so the folder can be moved or shared together with its
images. Media elsewhere keeps an absolute path. Loading resolves relative
paths against wherever the project folder is now, so in memory every local
path is absolute; projects saved before this keep loading, and media inside
the folder becomes relative on their next save.

JSONL is used because asset lists can grow large and line-oriented files are
friendly to incremental tooling.

### `annotations.jsonl`

Stores one annotation record per line.

This is the file expected to grow the fastest in real annotation projects.

### `classifications.jsonl`

Stores one image classification record per line. Projects saved before
classifications existed have no such file and load with none.

## Save Flow

`LocalProjectStore::save_dataset()` never writes over a project file in place:

1. Validates the dataset.
2. Creates the project directory if needed.
3. Writes each file (classifications, annotations, assets, labels, manifest)
   to a hidden temporary sibling such as `.annotations.jsonl.<pid>.<n>.tmp`,
   flushes it, and syncs it to disk. Errors from the final flush are reported,
   so a full disk fails the save instead of truncating a file.
4. Only when every file is written, renames each temporary file over its
   original, then syncs the folder so the renames survive a crash.

`save_if_unchanged()` does the same, but first checks that the project files
are still the ones the app last read or wrote, and otherwise fails with
`ChangedOnDisk` and leaves them alone. A `ProjectStamp` remembers each file's
size, modification time, and a hash of its contents. The hash is only read
again when the size or time moved, so switching a Git branch and back is not a
change. There is no lock file, since Git and DVC would not honor one.

If anything fails before the renames, the temporary files are deleted and the
previous save is left untouched. A crash between two renames can leave files
from two consecutive saves side by side; the repairing load below handles the
mismatched records that can cause.

In the desktop app, every save goes through one pipeline with at most one save
in flight, so Ctrl+S never writes at the same time as an autosave. Closing the
window, and creating or opening another project, wait for pending changes to
reach disk, and ask before discarding a project that was never saved to a
folder. A failed save or autosave raises an
error notification that stays until dismissed, as well as the status message,
and is retried after the next edit.

### Projects without a folder

A project that was never saved has no folder to autosave to, so the app keeps a
copy in `notatus/unsaved/<project id>` in the user's config folder, written on
the same schedule. Saving the project to a folder or choosing "Don't save"
deletes the copy. When the app starts and finds one, from a session that
crashed or lost power, it offers to restore or delete it. Closing the offer
keeps the copy for the next start. A restored project still counts as unsaved.

A lock file beside each copy, held while a window has the project, keeps other
windows from offering it.

### When the files changed on disk

The app saves with `save_if_unchanged()`. When `git pull`, `dvc checkout`, or a
second window wrote to an open project, saving pauses and a notification asks
which version to keep. The app also looks when its window gets the focus back,
so a pull is noticed before anyone draws on the old version. "Load disk version" first saves a copy of unsaved
changes, and "Keep mine" first copies the files on disk, both to
`.notatus-recovery/<UTC timestamp>/`. Until one is picked nothing is
overwritten, the title bar says "Changed on disk", and Ctrl+S asks again.

## Load Flow

`LocalProjectStore::load_dataset()` is strict:

1. Reads the manifest.
2. Reads labels, assets, annotations, and classifications. A file that is not
   there is an error, not an empty list: saves always write all of them, so
   it was lost, or never fetched with a tool such as DVC, and the next save
   would write the emptiness over it. Only classifications may be absent, in
   projects saved before they existed.
3. Validates the reconstructed dataset, failing on the first problem.

`LocalProjectStore::load_dataset_with_report()` is what the app uses to open
projects. A single bad record no longer makes a project impossible to open:

1. Reads the manifest and labels, which must parse, and checks the schema
   version is supported.
2. Reads the JSONL files line by line, skipping lines that are not valid JSON.
3. Skips duplicate ids, media with an invalid size, annotations and
   classifications that reference missing media or labels, and geometry
   outside its image. Invalid confidences are cleared and empty names replaced
   rather than dropping the record.
4. When anything was skipped or changed, copies the project files unchanged to
   `.notatus-recovery/<UTC timestamp>/` before returning, so the next save
   cannot lose them.
5. Returns the repaired dataset with a `LoadReport` listing every issue. The
   app shows the first few in a notification.

## Error Handling

`StorageError` preserves path context for I/O and JSON failures. JSONL parse
errors include the line number when available.
