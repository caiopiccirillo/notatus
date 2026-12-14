//! Choosing which part of a dataset an export covers.

use crate::AnnotationFilter;
use notatus_core::{AssetStatus, Dataset, ReviewState};
use std::collections::{BTreeSet, HashSet};

/// A copy of `dataset` with only the media marked done and the records on
/// them.
///
/// Every exported image without annotations tells a model "nothing here",
/// so exporting media nobody has finished teaches it to miss objects. Labels
/// are kept whole, so class indices match an export of the full dataset.
pub fn finished_media(dataset: &Dataset) -> Dataset {
    let done: BTreeSet<_> = dataset
        .assets
        .iter()
        .filter(|asset| asset.status == AssetStatus::Done)
        .map(|asset| asset.id)
        .collect();

    Dataset {
        manifest: dataset.manifest.clone(),
        labels: dataset.labels.clone(),
        assets: dataset
            .assets
            .iter()
            .filter(|asset| done.contains(&asset.id))
            .cloned()
            .collect(),
        annotations: dataset
            .annotations
            .iter()
            .filter(|annotation| done.contains(&annotation.asset_id))
            .cloned()
            .collect(),
        classifications: dataset
            .classifications
            .iter()
            .filter(|classification| done.contains(&classification.asset_id))
            .cloned()
            .collect(),
    }
}

/// What an export would write, counted without copying the dataset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExportCounts {
    pub media: usize,
    pub annotations: usize,
    pub image_labels: usize,
    /// Records left out because they still wait for review.
    pub unreviewed: usize,
}

impl ExportCounts {
    /// Counts the records `filter` accepts, on media marked done only when
    /// `finished_only`, as [`finished_media`] selects them.
    pub fn of(dataset: &Dataset, filter: &AnnotationFilter, finished_only: bool) -> Self {
        let media: HashSet<_> = dataset
            .assets
            .iter()
            .filter(|asset| !finished_only || asset.status == AssetStatus::Done)
            .map(|asset| asset.id)
            .collect();
        let mut counts = Self {
            media: media.len(),
            ..Self::default()
        };
        for annotation in &dataset.annotations {
            if !media.contains(&annotation.asset_id) {
                continue;
            }
            if filter.accepts(annotation) {
                counts.annotations += 1;
            } else if annotation.review_state == ReviewState::Draft {
                counts.unreviewed += 1;
            }
        }
        for classification in &dataset.classifications {
            if !media.contains(&classification.asset_id) {
                continue;
            }
            if filter.accepts_classification(classification) {
                counts.image_labels += 1;
            } else if classification.review_state == ReviewState::Draft {
                counts.unreviewed += 1;
            }
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notatus_core::{
        AnnotationGeometry, AnnotationRecord, AnnotationSource, AssetLocation, AssetRecord,
        BoundingBox, ClassificationRecord, ModelProvenance, ReviewPolicy,
    };

    #[test]
    fn keeps_only_finished_media_and_their_records() {
        let mut dataset = Dataset::new("demo");
        let car = dataset.add_label("car");
        let person = dataset.add_label("person");
        let mut finished = AssetRecord::new_image(AssetLocation::local("a.jpg"), 10, 10).unwrap();
        finished.status = AssetStatus::Done;
        let finished = dataset.add_asset(finished);
        let pending = dataset
            .add_asset(AssetRecord::new_image(AssetLocation::local("b.jpg"), 10, 10).unwrap());
        let bbox = AnnotationGeometry::Bbox(BoundingBox::from_xywh(1.0, 1.0, 2.0, 2.0).unwrap());
        for asset_id in [finished, pending] {
            dataset.add_annotation(AnnotationRecord::new_human(
                asset_id,
                car,
                bbox.clone(),
                None,
            ));
            dataset.add_classification(ClassificationRecord::new_human(asset_id, person, None));
        }

        let selected = finished_media(&dataset);

        assert_eq!(selected.labels, dataset.labels);
        assert_eq!(selected.assets.len(), 1);
        assert_eq!(selected.assets[0].id, finished);
        assert!(selected.annotations.iter().all(|a| a.asset_id == finished));
        assert_eq!(selected.annotations.len(), 1);
        assert_eq!(selected.classifications.len(), 1);
        assert!(selected.validate().is_ok());
    }

    #[test]
    fn counts_cover_only_the_media_that_is_exported() {
        let mut dataset = Dataset::new("demo");
        let car = dataset.add_label("car");
        let bbox = AnnotationGeometry::Bbox(BoundingBox::from_xywh(1.0, 1.0, 2.0, 2.0).unwrap());
        for status in [AssetStatus::Done, AssetStatus::Pending] {
            let mut asset = AssetRecord::new_image(AssetLocation::local("a.jpg"), 10, 10).unwrap();
            asset.status = status;
            let asset = dataset.add_asset(asset);
            dataset.add_classification(ClassificationRecord::new_human(asset, car, None));
            let drawn = AnnotationRecord::new_human(asset, car, bbox.clone(), None);
            let mut suggested = drawn.clone();
            suggested.id = notatus_core::AnnotationId::new();
            suggested.source = AnnotationSource::Model(ModelProvenance {
                name: "detector".to_string(),
                version: None,
                invocation_id: None,
                metadata: Default::default(),
            });
            let mut rejected = suggested.clone();
            rejected.id = notatus_core::AnnotationId::new();
            rejected.review_state = ReviewState::Rejected;
            for annotation in [drawn, suggested, rejected] {
                dataset.add_annotation(annotation);
            }
        }
        let filter = AnnotationFilter::ready_for_training(ReviewPolicy::ModelSuggestions);

        assert_eq!(
            ExportCounts::of(&dataset, &filter, true),
            ExportCounts {
                media: 1,
                annotations: 1,
                image_labels: 1,
                unreviewed: 1,
            }
        );
        assert_eq!(ExportCounts::of(&dataset, &filter, false).annotations, 2);
    }
}
