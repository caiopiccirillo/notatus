use crate::output::{ensure_replaceable, write_files};
use crate::{AnnotationFilter, ExportError};
use notatus_core::{AnnotationGeometry, AssetId, BoundingBox, Dataset, LabelId, Metadata, Polygon};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CocoDataset {
    pub info: CocoInfo,
    pub images: Vec<CocoImage>,
    pub annotations: Vec<CocoAnnotation>,
    pub categories: Vec<CocoCategory>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CocoInfo {
    pub description: String,
    pub version: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CocoImage {
    pub id: u64,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CocoAnnotation {
    pub id: u64,
    pub image_id: u64,
    pub category_id: u64,
    pub bbox: [f64; 4],
    pub area: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segmentation: Vec<Vec<f64>>,
    pub iscrowd: u8,
    #[serde(skip_serializing_if = "Metadata::is_empty", default)]
    pub attributes: Metadata,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CocoCategory {
    pub id: u64,
    pub name: String,
    pub supercategory: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CocoExportSummary {
    pub image_count: usize,
    pub category_count: usize,
    pub annotation_count: usize,
}

#[tracing::instrument(level = "debug", skip_all, fields(
    assets = dataset.assets.len(),
    labels = dataset.labels.len(),
    annotations = dataset.annotations.len(),
))]
pub fn export_detection(
    dataset: &Dataset,
    filter: &AnnotationFilter,
) -> Result<CocoDataset, ExportError> {
    dataset.validate()?;

    let category_ids: BTreeMap<LabelId, u64> = dataset
        .labels
        .iter()
        .enumerate()
        .map(|(index, label)| (label.id, index as u64 + 1))
        .collect();
    let image_ids: BTreeMap<AssetId, u64> = dataset
        .assets
        .iter()
        .enumerate()
        .map(|(index, asset)| (asset.id, index as u64 + 1))
        .collect();

    let images: Vec<CocoImage> = dataset
        .assets
        .iter()
        .map(|asset| CocoImage {
            id: *image_ids
                .get(&asset.id)
                .expect("image id generated from same asset list"),
            file_name: asset.location.display_path().into_owned(),
            width: asset.dimensions.width,
            height: asset.dimensions.height,
        })
        .collect();

    let categories: Vec<CocoCategory> = dataset
        .labels
        .iter()
        .map(|label| CocoCategory {
            id: *category_ids
                .get(&label.id)
                .expect("category id generated from same label list"),
            name: label.name.clone(),
            supercategory: "object".to_string(),
        })
        .collect();

    let mut annotations = Vec::new();
    for annotation in dataset
        .annotations
        .iter()
        .filter(|annotation| filter.accepts(annotation))
    {
        let geometry = coco_geometry(&annotation.geometry)?;

        let mut attributes = annotation.metadata.clone();
        attributes.insert(
            "notatus_annotation_id".to_string(),
            Value::String(annotation.id.to_string()),
        );
        attributes.insert(
            "review_state".to_string(),
            Value::String(format!("{:?}", annotation.review_state).to_lowercase()),
        );
        if let Some(confidence) = annotation.confidence {
            attributes.insert("confidence".to_string(), Value::from(confidence));
        }
        if annotation.human_edited {
            attributes.insert("human_edited".to_string(), Value::Bool(true));
        }

        annotations.push(CocoAnnotation {
            id: annotations.len() as u64 + 1,
            image_id: *image_ids
                .get(&annotation.asset_id)
                .ok_or(ExportError::UnknownAsset {
                    asset_id: annotation.asset_id,
                })?,
            category_id: *category_ids.get(&annotation.label_id).ok_or(
                ExportError::UnknownLabel {
                    label_id: annotation.label_id,
                },
            )?,
            bbox: [
                geometry.bbox.x,
                geometry.bbox.y,
                geometry.bbox.width,
                geometry.bbox.height,
            ],
            area: geometry.area,
            segmentation: geometry.segmentation,
            iscrowd: 0,
            attributes,
        });
    }

    tracing::info!(
        image_count = images.len(),
        category_count = categories.len(),
        annotation_count = annotations.len(),
        "COCO detection export complete"
    );
    Ok(CocoDataset {
        info: CocoInfo {
            description: dataset.manifest.project.name.clone(),
            version: dataset.manifest.schema_version.to_string(),
        },
        images,
        annotations,
        categories,
    })
}

struct CocoGeometry {
    bbox: BoundingBox,
    area: f64,
    segmentation: Vec<Vec<f64>>,
}

fn coco_geometry(geometry: &AnnotationGeometry) -> Result<CocoGeometry, ExportError> {
    match geometry {
        AnnotationGeometry::Bbox(bbox) => Ok(CocoGeometry {
            bbox: *bbox,
            area: bbox.area(),
            segmentation: Vec::new(),
        }),
        AnnotationGeometry::Polygon(polygon) => Ok(CocoGeometry {
            bbox: polygon.bounding_box()?,
            area: polygon.area(),
            segmentation: vec![flatten_polygon(polygon)],
        }),
    }
}

fn flatten_polygon(polygon: &Polygon) -> Vec<f64> {
    polygon
        .points
        .iter()
        .flat_map(|point| [point.x, point.y])
        .collect()
}

/// What the export is called in its folder.
const FILE: &str = "annotations.json";

/// Fails if exporting to `output_dir` would replace files Notatus did not
/// write. Exports check this themselves; this is for asking beforehand.
pub fn check_output(output_dir: impl AsRef<Path>) -> Result<(), ExportError> {
    ensure_replaceable(output_dir.as_ref(), &[FILE])
}

#[tracing::instrument(level = "info", skip_all, fields(output_dir = %output_dir.as_ref().display()))]
pub fn write_detection_export(
    dataset: &Dataset,
    filter: &AnnotationFilter,
    output_dir: impl AsRef<Path>,
) -> Result<CocoExportSummary, ExportError> {
    let output_dir = output_dir.as_ref();
    let exported = export_detection(dataset, filter)?;
    let contents = serde_json::to_string_pretty(&exported).map_err(|source| ExportError::Json {
        path: output_dir.join(FILE),
        source,
    })?;
    write_files(output_dir, &[(FILE, &contents)])?;

    let summary = CocoExportSummary {
        image_count: exported.images.len(),
        category_count: exported.categories.len(),
        annotation_count: exported.annotations.len(),
    };

    tracing::info!(
        image_count = summary.image_count,
        category_count = summary.category_count,
        annotation_count = summary.annotation_count,
        "COCO detection export written"
    );
    Ok(summary)
}
