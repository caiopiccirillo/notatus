use super::options::ExportOptions;
use super::workflow::push_export_workflow_notification;
use crate::app::helpers::plural;
use crate::app::window::NotatusWindow;
use gpui::{App, Context, PathPromptOptions, SharedString, Task, Window};
use gpui_component::WindowExt as _;
use gpui_component::notification::Notification;
use notatus_core::Dataset;
use notatus_export::{AnnotationFilter, classification, coco, yolo};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub(in crate::app) fn export_annotations(
    view: gpui::WeakEntity<NotatusWindow>,
    window: &mut Window,
    cx: &mut App,
) {
    let issue = view
        .update(cx, |notatus, cx| {
            let issue = notatus.export_workflow_issue();
            if let Some(issue) = issue {
                notatus.apply_export_workflow_issue(issue, cx);
            } else {
                notatus.status_message = Some("Choose an export folder".to_string());
                cx.notify();
            }
            issue
        })
        .unwrap_or(None);

    if let Some(issue) = issue {
        push_export_workflow_notification(issue, window, cx);
        return;
    }

    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(SharedString::from("Export annotations")),
    });

    window
        .spawn(cx, async move |window| match paths.await {
            Ok(Ok(Some(paths))) => {
                let Some(output_dir) = paths.into_iter().next() else {
                    return;
                };
                let _ = view.update_in(window, |notatus, window, cx| {
                    notatus.start_export(output_dir, window, cx);
                });
            }
            Ok(Ok(None)) => {
                let _ = view.update_in(window, |notatus, _, cx| {
                    notatus.status_message = Some("Export cancelled".to_string());
                    cx.notify();
                });
            }
            Ok(Err(error)) => {
                let _ = view.update_in(window, |notatus, window, cx| {
                    let message = format!("Export picker failed: {error}");
                    push_export_error_notification(message.clone(), window, cx);
                    notatus.status_message = Some(message);
                    cx.notify();
                });
            }
            Err(_) => {
                let _ = view.update_in(window, |notatus, window, cx| {
                    let message = "Export picker closed unexpectedly".to_string();
                    push_export_error_notification(message.clone(), window, cx);
                    notatus.status_message = Some(message);
                    cx.notify();
                });
            }
        })
        .detach();
}

/// How often the status bar redraws the progress of an export.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// The export in progress.
pub(in crate::app) struct ExportJob {
    /// Images copied so far, written by the export's thread.
    copied: Arc<AtomicUsize>,
    total: usize,
    _export: Task<()>,
    _redraw: Task<()>,
}

/// How many of an export's images are copied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) struct ExportProgress {
    pub(in crate::app) done: usize,
    pub(in crate::app) total: usize,
}

impl NotatusWindow {
    pub(in crate::app) fn export_progress(&self) -> Option<ExportProgress> {
        self.export_job.as_ref().map(|job| ExportProgress {
            done: job.copied.load(Ordering::Relaxed),
            total: job.total,
        })
    }

    pub(in crate::app) fn is_exporting(&self) -> bool {
        self.export_job.is_some()
    }

    /// Exports the project as it is now to `output_dir` on a background
    /// thread, since copying the images can take minutes, and reports the
    /// result. Only one export runs at a time: two into the same folder
    /// would overwrite each other's files.
    pub(in crate::app) fn start_export(
        &mut self,
        output_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_exporting() {
            self.status_message = Some("An export is already in progress".to_string());
            return cx.notify();
        }
        let request = ExportRequest::new(self.state.dataset(), self.export);
        let total = request.objects.assets.len();
        let copied = Arc::new(AtomicUsize::new(0));
        let export = cx.background_executor().spawn({
            let copied = copied.clone();
            async move {
                run_export(request, &output_dir, |images| {
                    copied.store(images, Ordering::Relaxed);
                })
            }
        });
        self.export_job = Some(ExportJob {
            copied,
            total,
            _export: cx.spawn_in(window, async move |this, cx| {
                let result = export.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.finish_export(result, window, cx)
                });
            }),
            _redraw: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(PROGRESS_INTERVAL).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        });
        self.status_message = None;
        cx.notify();
    }

    fn finish_export(
        &mut self,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_job = None;
        match result {
            Ok(summary) => {
                push_export_success_notification(summary.clone(), window, cx);
                self.status_message = Some(summary);
            }
            Err(error) => {
                let message = format!("Export failed: {error}");
                push_export_error_notification(message.clone(), window, cx);
                self.status_message = Some(message);
            }
        }
        cx.notify();
    }
}

/// The part of a dataset to export, and how.
struct ExportRequest {
    dataset: Dataset,
    /// The dataset for the object formats, without the media whose
    /// annotations still wait for review.
    objects: Dataset,
    filter: AnnotationFilter,
    options: ExportOptions,
    /// Media left out for not being done.
    left_out: usize,
}

impl ExportRequest {
    fn new(dataset: &Dataset, options: ExportOptions) -> Self {
        let selected = if options.finished_only {
            notatus_export::finished_media(dataset)
        } else {
            dataset.clone()
        };
        let filter = AnnotationFilter::ready_for_training(dataset.manifest.review);
        Self {
            objects: notatus_export::reviewed_media(&selected, &filter),
            filter,
            left_out: dataset.assets.len() - selected.assets.len(),
            dataset: selected,
            options,
        }
    }
}

struct ExportResultNotification;

fn push_export_success_notification(
    message: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::success(message)
            .id1::<ExportResultNotification>("success")
            .title("Export complete"),
        cx,
    );
}

fn push_export_error_notification(
    message: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::error(message)
            .id1::<ExportResultNotification>("error")
            .title("Export failed")
            .autohide(false),
        cx,
    );
}

/// Writes the chosen formats, calling `on_image` with the number of images
/// copied so far, and describes what was written.
fn run_export(
    request: ExportRequest,
    output_dir: &Path,
    on_image: impl FnMut(usize),
) -> Result<String, String> {
    let left_out = request.left_out;
    let held_back = request.dataset.assets.len() - request.objects.assets.len();
    let [yolo_dir, coco_dir, classification_dir] =
        ["yolo", "coco", "classification"].map(|format| output_dir.join(format));
    // Before the first format is written, as copying the images can take
    // minutes and a later refusal would leave the export half done.
    if request.options.yolo {
        yolo::check_output(&yolo_dir).map_err(|error| error.to_string())?;
    }
    if request.options.coco {
        coco::check_output(&coco_dir).map_err(|error| error.to_string())?;
    }
    if request.options.classifications {
        classification::check_output(&classification_dir).map_err(|error| error.to_string())?;
    }

    let mut formats = Vec::new();
    let mut annotation_count = 0;
    let mut classification_count = 0;

    let mut polygons_as_boxes = 0;
    if request.options.yolo {
        let summary = yolo::write_detection_export_with_progress(
            &request.objects,
            &request.filter,
            &yolo_dir,
            on_image,
        )
        .map_err(|error| error.to_string())?;
        formats.push("YOLO");
        polygons_as_boxes = summary.polygons_as_boxes;
        annotation_count = annotation_count.max(summary.annotation_count);
    }

    if request.options.coco {
        let summary = coco::write_detection_export(&request.objects, &request.filter, &coco_dir)
            .map_err(|error| error.to_string())?;
        formats.push("COCO");
        annotation_count = annotation_count.max(summary.annotation_count);
    }

    if request.options.classifications {
        let summary = classification::write_classification_export(
            &request.dataset,
            &request.filter,
            &classification_dir,
        )
        .map_err(|error| error.to_string())?;
        formats.push("Classification");
        classification_count = summary.classification_count;
    }

    let mut summary = format!(
        "Exported {} object annotation{} and {} image label{} as {}",
        annotation_count,
        plural(annotation_count),
        classification_count,
        plural(classification_count),
        formats.join(" and ")
    );
    if polygons_as_boxes > 0 {
        summary.push_str(&format!(
            "; YOLO holds {polygons_as_boxes} polygon{} as boxes",
            plural(polygons_as_boxes)
        ));
    }
    if held_back > 0 && request.options.has_object_format() {
        summary.push_str(&format!("; left out {held_back} media still to review"));
    }
    if left_out > 0 {
        summary.push_str(&format!(
            "; left out {left_out} unfinished media item{}",
            plural(left_out)
        ));
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notatus_core::{AnnotationGeometry, AssetStatus};
    use notatus_core::{
        AnnotationRecord, AssetLocation, AssetRecord, BoundingBox, ClassificationRecord,
    };

    fn two_media_dataset() -> Dataset {
        let mut dataset = Dataset::new("demo");
        let label_id = dataset.add_label("car");
        for (name, status) in [
            ("done.jpg", AssetStatus::Done),
            ("todo.jpg", AssetStatus::Pending),
        ] {
            let mut asset = AssetRecord::new_image(AssetLocation::local(name), 100, 100).unwrap();
            asset.status = status;
            let asset_id = dataset.add_asset(asset);
            dataset.add_annotation(AnnotationRecord::new_human(
                asset_id,
                label_id,
                AnnotationGeometry::Bbox(BoundingBox::from_xywh(1.0, 1.0, 9.0, 9.0).unwrap()),
                None,
            ));
        }
        dataset
    }

    fn request(finished_only: bool) -> ExportRequest {
        let options = ExportOptions {
            yolo: false,
            coco: true,
            classifications: false,
            finished_only,
        };
        ExportRequest::new(&two_media_dataset(), options)
    }

    fn exported_images(output: &Path) -> usize {
        std::fs::read_to_string(output.join("coco/annotations.json"))
            .unwrap()
            .matches("\"file_name\"")
            .count()
    }

    #[test]
    fn finished_only_leaves_out_unfinished_media() {
        let output = tempfile::tempdir().unwrap();

        let summary = run_export(request(true), output.path(), |_| {}).unwrap();

        assert_eq!(exported_images(output.path()), 1);
        assert!(
            summary.ends_with("left out 1 unfinished media item"),
            "{summary}"
        );
    }

    #[test]
    fn exporting_everything_keeps_unfinished_media() {
        let output = tempfile::tempdir().unwrap();

        let summary = run_export(request(false), output.path(), |_| {}).unwrap();

        assert_eq!(exported_images(output.path()), 2);
        assert!(!summary.contains("left out"));
    }

    #[test]
    fn media_with_unreviewed_suggestions_stay_out_of_the_object_formats() {
        let output = tempfile::tempdir().unwrap();
        let mut dataset = two_media_dataset();
        let (asset, label) = (dataset.assets[1].id, dataset.labels[0].id);
        let geometry = dataset.annotations[1].geometry.clone();
        let model = notatus_core::ModelProvenance {
            name: "detector".to_string(),
            version: None,
            invocation_id: None,
            metadata: Default::default(),
        };
        dataset.add_annotation(AnnotationRecord::new_model(
            asset, label, geometry, model, None,
        ));
        dataset.add_classification(ClassificationRecord::new_human(asset, label, None));
        let options = ExportOptions {
            yolo: false,
            finished_only: false,
            ..Default::default()
        };

        let request = ExportRequest::new(&dataset, options);
        let summary = run_export(request, output.path(), |_| {}).unwrap();

        assert_eq!(exported_images(output.path()), 1);
        assert_eq!(
            summary,
            "Exported 1 object annotation and 1 image label as COCO and Classification; \
             left out 1 media still to review"
        );
    }

    #[test]
    fn nothing_is_written_when_one_format_cannot_be() {
        let output = tempfile::tempdir().unwrap();
        let taken = output.path().join("classification/classifications.csv");
        std::fs::create_dir(taken.parent().unwrap()).unwrap();
        std::fs::write(&taken, "from elsewhere").unwrap();
        let mut request = request(true);
        request.options.classifications = true;

        let error = run_export(request, output.path(), |_| {}).unwrap_err();

        assert!(error.contains("classifications.csv"), "{error}");
        assert!(!output.path().join("coco").exists());
    }
}
