# Import and Export

Format adapters live in `crates/notatus-export`.

The adapters translate between external formats and the canonical `Dataset`
schema. They do not own annotation semantics.

## Annotation Filter

Exports use `AnnotationFilter` to decide which annotations should be written.

Implemented filters:

- `accepted_and_reviewed`
- `all_non_rejected`
- `ready_for_training(policy)`: every record that is not rejected and that the
  project's `ReviewPolicy` wants no review of. Model predictions still in
  draft are always left out, because nobody has checked them. With a second
  check on, so are drawn and imported shapes nobody has accepted. Image labels
  people add always count, as they have no review step. The desktop app
  exports with this filter.

The default filter exports accepted and reviewed annotations only.

## Finished Media

`finished_media(dataset)` returns a copy holding only media marked done and
the records on them. Every exported image without annotations tells a model
there is nothing in it, so exporting unfinished media teaches it to miss
objects. Labels are kept whole so class indices match a full export.

The desktop export dialog applies it through its "Only media marked done"
switch, which is on by default.

## Reviewed Media

`reviewed_media(dataset, filter)` returns a copy without the media that hold
annotations waiting for review, as the filter sees them. Exported without
those annotations, such an image would tell a model that nothing is there.

The desktop app writes the YOLO and COCO exports from it. The export dialog
says how many media are held back, and when that is all of them, asks for a
review instead. Image labels are exported from every chosen media, since each
one stands on its own.

## YOLO Detection Export

YOLO export produces one annotation file per asset:

```rust
pub struct YoloAnnotationFile {
    pub asset_id: AssetId,
    pub image_path: String,
    pub contents: String,
}
```

Each line uses the YOLO detection format:

```text
class_index center_x center_y width height
```

Coordinates are normalized to the image dimensions. The core schema stores
pixel coordinates, so export performs the conversion at the boundary.

The detection format holds only boxes, so a polygon is written as the box
around it and counted in `YoloExportSummary::polygons_as_boxes`. Leaving it out
would tell a model that nothing is there.

The filesystem writer creates a dataset Ultralytics can train on directly
(`yolo detect train data=yolo/data.yaml`):

```text
yolo/
  .notatus-export        lists the files the next export may replace
  data.yaml              absolute dataset path, split folders, class names
  classes.txt            class names in dataset order
  images/<split>/<name>  copies of the images
  labels/<split>/<stem>.txt
```

- Splits come from each asset's `split`; unassigned media goes to `train`.
  When no media is in the validation split, `val` points at `images/train`.
- Images keep their file names. When two images in a split share a stem, the
  later one gets a short asset-id suffix, and its label file matches.
- Images are copied rather than hard-linked, so tools that edit exported
  images in place cannot change the originals. `fs::copy` clones files on
  file systems that support it.
- The export is built in a hidden sibling folder and swapped in at the end. A
  failure, such as a missing image, leaves any earlier export intact, and no
  label files from an earlier export are left behind.
- An existing output folder is written to only when it is empty or carries the
  `.notatus-export` marker; any other folder is refused with
  `ExportError::OutputExists`.
- Files Notatus did not write, such as training runs, are kept. When one sits
  among the exported images or labels, the export is refused before it starts,
  since replacing those folders would delete it. Caches that Ultralytics leaves
  there are deleted, as they no longer match the labels.
- Only media stored at local paths can be exported for now.

## YOLO Detection Import

YOLO import reads:

```rust
pub struct YoloImportFile {
    pub asset_id: AssetId,
    pub contents: String,
}
```

For each line, the adapter:

1. Finds the referenced asset.
2. Parses the class index.
3. Resolves the class index against `dataset.labels`.
4. Converts normalized YOLO coordinates to pixel-space `BoundingBox`. Values
   up to `1e-3` outside `0..=1`, which rounding produces for boxes touching
   the image edge, are accepted and the box is clipped to the image.
5. Creates an imported draft annotation.

Imported annotations use:

```rust
AnnotationSource::Imported
```

with format set to `yolo`.

## COCO Detection Export

COCO export produces:

```rust
pub struct CocoDataset {
    pub info: CocoInfo,
    pub images: Vec<CocoImage>,
    pub annotations: Vec<CocoAnnotation>,
    pub categories: Vec<CocoCategory>,
}
```

Asset IDs and label IDs are translated to COCO integer IDs at export time.

Each exported annotation includes:

- COCO bounding box
- area
- category ID
- image ID
- `iscrowd = 0`
- Notatus annotation ID in attributes
- review state in attributes
- confidence when present

Polygons are written as a `segmentation`, along with the box around them.

The filesystem writer creates:

```text
coco/
  .notatus-export        lists the files the next export may replace
  annotations.json
```

An `annotations.json` the marker does not list is never overwritten; the export
is refused with `ExportError::OutputExists`.

## Classification Export

`write_classification_export` writes the image classifications the filter
accepts as both `classifications.json` and `classifications.csv`, one row per
image label with its media path, label name, review state, and confidence.

```text
classification/
  .notatus-export        lists the files the next export may replace
  classifications.json
  classifications.csv
```

As with COCO, files the marker does not list are never overwritten.

## Export From the App

File → Export annotations (Ctrl+E) opens a dialog with a checkbox per format,
the finished-media switch, and a summary of what will be written, which
follows the choices as they change. At least one format stays checked. It then
asks for a folder and writes each chosen format into its own subfolder:
`yolo/`, `coco/`, and `classification/`. The choices last for the session.

The export runs in the background on a copy of the project as it was when it
started. The status bar shows how many images have been copied, and one export
runs at a time.

## Error Handling

`ExportError` covers:

- invalid dataset validation
- invalid geometry
- unknown assets
- unknown labels
- invalid YOLO lines
- images that cannot be read or copied, and media stored remotely
- output folders that Notatus did not write
