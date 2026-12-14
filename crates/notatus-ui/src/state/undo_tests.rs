//! Undo and redo against long random runs of edits: undoing every step must
//! restore the project as it started, and redoing them all must bring back
//! the result, whatever mix of edits came between.

use super::*;
use notatus_core::{
    AnnotationGeometry, AnnotationRecord, AssetStatus, BoundingBox, ModelProvenance, Point,
    Polygon, ReviewState,
};

/// A small deterministic generator, so a failing run can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // Numerical Recipes' 64-bit LCG constants.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.below(items.len())])
    }

    fn coordinate(&mut self) -> f64 {
        self.below(80) as f64
    }
}

/// Everything undo restores: the dataset and what was selected.
fn observable(
    state: &UiState,
) -> (
    Dataset,
    Option<AssetId>,
    Option<AnnotationId>,
    Option<LabelId>,
) {
    (
        state.dataset.clone(),
        state.selected_asset,
        state.selected_annotation,
        state.selected_label,
    )
}

fn model_suggestion(asset: AssetId, label: LabelId, rng: &mut Rng) -> AnnotationRecord {
    AnnotationRecord::new_model(
        asset,
        label,
        AnnotationGeometry::Bbox(
            BoundingBox::from_xywh(rng.coordinate(), rng.coordinate(), 10.0, 10.0).unwrap(),
        ),
        ModelProvenance {
            name: "detector".to_string(),
            version: None,
            invocation_id: None,
            metadata: Default::default(),
        },
        Some(rng.below(100) as f32 / 100.0),
    )
}

/// Applies one random edit. Edits that the state refuses are fine: they
/// must leave no undo step behind.
fn random_edit(state: &mut UiState, rng: &mut Rng) {
    let labels: Vec<_> = state.dataset.labels.iter().map(|label| label.id).collect();
    let assets: Vec<_> = state.dataset.assets.iter().map(|asset| asset.id).collect();
    let annotations: Vec<_> = state
        .dataset
        .annotations
        .iter()
        .map(|annotation| annotation.id)
        .collect();
    let classifications: Vec<_> = state
        .dataset
        .classifications
        .iter()
        .map(|classification| classification.id)
        .collect();
    let bbox = |rng: &mut Rng| {
        BoundingBox::from_xywh(rng.coordinate(), rng.coordinate(), 10.0, 10.0).unwrap()
    };

    match rng.below(20) {
        0 | 1 => {
            state.add_label(format!("label {}", rng.below(1000)));
        }
        2 => {
            if let Some(label) = rng.pick(&labels) {
                let _ = state.update_label_name(label, format!("renamed {}", rng.below(1000)));
            }
        }
        3 => {
            if let Some(label) = rng.pick(&labels) {
                let _ = state.update_label_color(label, Some(format!("#{:06x}", rng.next())));
            }
        }
        4 => {
            if let Some(label) = rng.pick(&labels) {
                let _ = state.remove_label(label);
            }
        }
        5 | 6 => {
            let _ =
                state.add_local_image_asset(format!("images/{}.jpg", rng.below(1000)), 100, 100);
        }
        7 => {
            if let Some(asset) = rng.pick(&assets) {
                let _ = state.remove_asset(asset);
            }
        }
        8 => {
            if let Some(asset) = rng.pick(&assets) {
                let status = if rng.below(2) == 0 {
                    AssetStatus::Done
                } else {
                    AssetStatus::Pending
                };
                let _ = state.set_asset_status(asset, status);
            }
        }
        9 | 10 => {
            if let (Some(asset), Some(label)) = (rng.pick(&assets), rng.pick(&labels)) {
                let _ = state.add_human_bbox(asset, label, bbox(rng), None);
            }
        }
        11 => {
            if let (Some(asset), Some(label)) = (rng.pick(&assets), rng.pick(&labels)) {
                let (x, y) = (rng.coordinate(), rng.coordinate());
                let polygon = Polygon::new(vec![
                    Point::new(x, y).unwrap(),
                    Point::new(x + 10.0, y).unwrap(),
                    Point::new(x, y + 10.0).unwrap(),
                ])
                .unwrap();
                let _ = state.add_human_polygon(asset, label, polygon, None);
            }
        }
        12 => {
            // A drag: several moves of one box, coalesced into one step.
            if let Some(annotation) = rng.pick(&annotations) {
                for _ in 0..rng.below(4) + 1 {
                    let _ = state.update_annotation_bbox(annotation, bbox(rng));
                }
                state.break_history_coalescing();
            }
        }
        13 => {
            if let (Some(annotation), Some(label)) = (rng.pick(&annotations), rng.pick(&labels)) {
                let _ = state.update_annotation_label(annotation, label);
            }
        }
        14 => {
            if let Some(annotation) = rng.pick(&annotations) {
                let review = [
                    ReviewState::Draft,
                    ReviewState::Accepted,
                    ReviewState::Rejected,
                    ReviewState::Reviewed,
                ][rng.below(4)];
                let _ = state.set_annotation_review_state(annotation, review);
            }
        }
        15 => {
            if let Some(annotation) = rng.pick(&annotations) {
                let _ = state.remove_annotation(annotation);
            }
        }
        16 => {
            if let (Some(asset), Some(label)) = (rng.pick(&assets), rng.pick(&labels)) {
                let _ = state.toggle_image_classification(asset, label);
            }
        }
        17 => {
            if let Some(classification) = rng.pick(&classifications) {
                let _ = state.remove_classification(classification);
            }
        }
        18 => {
            if let (Some(asset), Some(label)) = (rng.pick(&assets), rng.pick(&labels)) {
                let predictions = (0..rng.below(3))
                    .map(|_| model_suggestion(asset, label, rng))
                    .collect();
                let _ = state.apply_model_predictions(asset, predictions);
            }
        }
        _ => {
            // Typing a name: each keystroke coalesces into one step.
            for length in 1..rng.below(4) + 2 {
                let _ = state.rename_project("p".repeat(length));
            }
            state.break_history_coalescing();
        }
    }
}

#[test]
fn undoing_every_edit_restores_the_start_and_redoing_restores_the_end() {
    for seed in 0..40 {
        let mut rng = Rng(seed);
        let mut state = UiState::new_project("demo");
        // Some data to start from, outside the undo history under test.
        let car = state.add_label("car");
        let asset = state
            .add_local_image_asset("images/a.jpg", 100, 100)
            .unwrap();
        state
            .add_human_bbox(
                asset,
                car,
                BoundingBox::from_xywh(1.0, 1.0, 5.0, 5.0).unwrap(),
                None,
            )
            .unwrap();
        state.history = Default::default();
        let start = observable(&state);
        let start_revision = state.revision();

        for _ in 0..120 {
            random_edit(&mut state, &mut rng);
            // Now and then, undo a few steps and carry on from there.
            if rng.below(10) == 0 {
                for _ in 0..rng.below(4) {
                    state.undo();
                }
            }
        }
        // The run may stop right after an undo; the end is past what it undid.
        while state.redo().is_some() {}
        state.dataset.validate().unwrap();
        let end = observable(&state);
        let end_revision = state.revision();

        let mut steps = 0;
        while state.undo().is_some() {
            steps += 1;
            state.dataset.validate().unwrap();
        }
        assert!(steps > 0, "seed {seed} made no undoable edit");
        // The selection comes back as it was when each edit began, which
        // may differ from before the first one; the dataset must not.
        assert_eq!(state.dataset, start.0, "seed {seed}: undo all");
        assert_eq!(state.revision(), start_revision, "seed {seed}");

        while state.redo().is_some() {}
        let redone = observable(&state);
        assert_eq!(redone.0, end.0, "seed {seed}: redo all, dataset");
        assert_eq!(
            (redone.1, redone.2, redone.3),
            (end.1, end.2, end.3),
            "seed {seed}: redo all, selection"
        );
        assert_eq!(state.revision(), end_revision, "seed {seed}");
    }
}

#[test]
fn a_batch_is_one_step_and_an_empty_batch_leaves_no_step() {
    let mut state = UiState::new_project("demo");
    let car = state.add_label("car");
    let start = observable(&state);

    state.batch("Create label", |state| {
        let label = state.add_label("person");
        state
            .update_label_color(label, Some("#ff0000".into()))
            .unwrap();
    });
    assert_eq!(state.undo_description(), Some("Create label"));
    state.undo();
    assert_eq!(observable(&state), start);

    // A redo survives a batch that changed nothing.
    state.redo();
    state.undo();
    state.batch("Nothing", |state| {
        let _ = state.update_label_color(car, None);
    });
    assert_eq!(state.redo_description(), Some("Create label"));
}

#[test]
fn undo_history_grows_with_what_changed_not_with_the_project() {
    // A project of 20,000 annotations, opened as it would be from disk.
    let mut dataset = Dataset::new("large");
    let car = dataset.add_label("car");
    let asset = dataset.add_asset(
        notatus_core::AssetRecord::new_image(notatus_core::AssetLocation::local("a.jpg"), 100, 100)
            .unwrap(),
    );
    for index in 0..20_000 {
        dataset.add_annotation(AnnotationRecord::new_human(
            asset,
            car,
            AnnotationGeometry::Bbox(
                BoundingBox::from_xywh((index % 80) as f64, 1.0, 5.0, 5.0).unwrap(),
            ),
            None,
        ));
    }
    let mut state = UiState::from_dataset(dataset).unwrap();
    let ids: Vec<_> = state
        .dataset
        .annotations
        .iter()
        .take(100)
        .map(|annotation| annotation.id)
        .collect();

    // A review pass: one decision per shape.
    for id in &ids {
        state
            .set_annotation_review_state(*id, ReviewState::Accepted)
            .unwrap();
    }
    // Each step holds the annotation before and after, nothing else.
    assert_eq!(state.history.records(), 2 * ids.len());

    // A drag of fifty moves is one step holding the box before and after.
    for x in 0..50 {
        state
            .update_annotation_bbox(
                ids[0],
                BoundingBox::from_xywh(x as f64, 2.0, 5.0, 5.0).unwrap(),
            )
            .unwrap();
    }
    state.break_history_coalescing();
    assert_eq!(state.history.records(), 2 * ids.len() + 2);

    // Removing the label takes every annotation with it, in one step that
    // holds them all, and undoing it brings them back in place.
    let before = state.dataset.clone();
    state.remove_label(car).unwrap();
    assert!(state.dataset.annotations.is_empty());
    state.undo();
    assert_eq!(state.dataset, before);
}
