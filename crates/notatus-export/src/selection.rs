//! Choosing which part of a dataset an export covers.

use crate::AnnotationFilter;
use notatus_core::{AssetId, AssetRecord, AssetStatus, Dataset, ReviewState};
use std::collections::HashSet;

/// A copy of `dataset` with only the media marked done and the records on
/// them.
///
/// Every exported image without annotations tells a model "nothing here",
/// so exporting media nobody has finished teaches it to miss objects. Labels
/// are kept whole, so class indices match an export of the full dataset.
pub fn finished_media(dataset: &Dataset) -> Dataset {
    media_where(dataset, |asset| asset.status == AssetStatus::Done)
}

/// A copy of `dataset` without the media that hold annotations waiting for
/// review, as `filter` sees them.
///
/// Such an image holds objects nobody has settled. Exported without them, it
/// tells a model that nothing is there.
pub fn reviewed_media(dataset: &Dataset, filter: &AnnotationFilter) -> Dataset {
    let waiting = media_awaiting_review(dataset, filter);
    media_where(dataset, |asset| !waiting.contains(&asset.id))
}

fn media_awaiting_review(dataset: &Dataset, filter: &AnnotationFilter) -> HashSet<AssetId> {
    dataset
        .annotations
        .iter()
        .filter(|annotation| filter.awaits_review(annotation))
        .map(|annotation| annotation.asset_id)
        .collect()
}

fn media_where(dataset: &Dataset, keep: impl Fn(&AssetRecord) -> bool) -> Dataset {
    let assets: Vec<_> = dataset
        .assets
        .iter()
        .filter(|asset| keep(asset))
        .cloned()
        .collect();
    let kept: HashSet<_> = assets.iter().map(|asset| asset.id).collect();

    Dataset {
        manifest: dataset.manifest.clone(),
        labels: dataset.labels.clone(),
        assets,
        annotations: dataset
            .annotations
            .iter()
            .filter(|annotation| kept.contains(&annotation.asset_id))
            .cloned()
            .collect(),
        classifications: dataset
            .classifications
            .iter()
            .filter(|classification| kept.contains(&classification.asset_id))
            .cloned()
            .collect(),
    }
}

/// What an export would write, counted without copying the dataset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExportCounts {
    /// The media chosen, before any is held back.
    pub media: usize,
    /// Media the object formats leave out, as [`reviewed_media`] does.
    pub held_back: usize,
    /// Annotations on the media that are not held back.
    pub annotations: usize,
    pub image_labels: usize,
    /// Annotations waiting for review, which hold their media back.
    pub unreviewed: usize,
    /// Image labels left out because they still wait for review.
    pub unreviewed_image_labels: usize,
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
        let waiting = media_awaiting_review(dataset, filter);
        let mut counts = Self {
            media: media.len(),
            held_back: media.intersection(&waiting).count(),
            ..Self::default()
        };
        for annotation in &dataset.annotations {
            if !media.contains(&annotation.asset_id) {
                continue;
            }
            if filter.awaits_review(annotation) {
                counts.unreviewed += 1;
            } else if filter.accepts(annotation) && !waiting.contains(&annotation.asset_id) {
                counts.annotations += 1;
            }
        }
        for classification in &dataset.classifications {
            if !media.contains(&classification.asset_id) {
                continue;
            }
            if filter.accepts_classification(classification) {
                counts.image_labels += 1;
            } else if classification.review_state == ReviewState::Draft {
                counts.unreviewed_image_labels += 1;
            }
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notatus_core::{
        AnnotationGeometry, AnnotationRecord, AssetLocation, BoundingBox, ClassificationRecord,
        ModelProvenance, ReviewPolicy,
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

    /// Media `a` with a drawn box and a rejected suggestion, `b` with a drawn
    /// box and a suggestion nobody reviewed. Both are done and labelled.
    fn partly_reviewed() -> Dataset {
        let mut dataset = Dataset::new("demo");
        let car = dataset.add_label("car");
        let bbox = AnnotationGeometry::Bbox(BoundingBox::from_xywh(1.0, 1.0, 2.0, 2.0).unwrap());
        let model = ModelProvenance {
            name: "detector".to_string(),
            version: None,
            invocation_id: None,
            metadata: Default::default(),
        };
        for (name, state) in [("a", ReviewState::Rejected), ("b", ReviewState::Draft)] {
            let mut asset = AssetRecord::new_image(AssetLocation::local(name), 10, 10).unwrap();
            asset.status = AssetStatus::Done;
            let asset = dataset.add_asset(asset);
            dataset.add_classification(ClassificationRecord::new_human(asset, car, None));
            dataset.add_annotation(AnnotationRecord::new_human(asset, car, bbox.clone(), None));
            let mut suggested =
                AnnotationRecord::new_model(asset, car, bbox.clone(), model.clone(), None);
            suggested.review_state = state;
            dataset.add_annotation(suggested);
        }
        dataset
    }

    #[test]
    fn media_with_unreviewed_suggestions_are_held_back() {
        let dataset = partly_reviewed();
        let filter = AnnotationFilter::ready_for_training(ReviewPolicy::ModelSuggestions);

        let reviewed = reviewed_media(&dataset, &filter);

        assert_eq!(reviewed.assets, dataset.assets[..1]);
        assert_eq!(reviewed.annotations, dataset.annotations[..2]);
        assert_eq!(
            ExportCounts::of(&dataset, &filter, true),
            ExportCounts {
                media: 2,
                held_back: 1,
                annotations: 1,
                // Image labels stand on their own.
                image_labels: 2,
                unreviewed: 1,
                unreviewed_image_labels: 0,
            }
        );
    }

    #[test]
    fn counts_cover_only_the_media_that_is_exported() {
        let mut dataset = partly_reviewed();
        dataset.assets[1].status = AssetStatus::Pending;
        let filter = AnnotationFilter::ready_for_training(ReviewPolicy::ModelSuggestions);

        let finished = ExportCounts::of(&dataset, &filter, true);

        assert_eq!((finished.media, finished.held_back), (1, 0));
        assert_eq!((finished.annotations, finished.image_labels), (1, 1));
        assert_eq!(finished.unreviewed, 0);
        assert_eq!(ExportCounts::of(&dataset, &filter, false).held_back, 1);
    }
}
