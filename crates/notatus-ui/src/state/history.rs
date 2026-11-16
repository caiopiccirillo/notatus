//! Undo history for [`crate::UiState`].
//!
//! Each step holds the [`Patch`] of what one change did to the dataset, the
//! selection, and the revision on the other side of it: before the change
//! while the step waits to be undone, after it while it waits to be redone.
//! Steps hold only the records a change touched, never the whole dataset.
//! Continuous edits (dragging a box, typing a name) share a coalescing key so
//! they collapse into a single undo step.

use super::change::Patch;
use notatus_core::{AnnotationId, AssetId, Dataset, LabelId};
use std::collections::VecDeque;

const HISTORY_LIMIT: usize = 200;

/// Groups consecutive changes of the same kind into one undo step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoalesceKey {
    ProjectName,
    LabelName(LabelId),
    LabelColor(LabelId),
    AnnotationGeometry(AnnotationId),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Selection {
    pub(crate) asset: Option<AssetId>,
    pub(crate) annotation: Option<AnnotationId>,
    pub(crate) label: Option<LabelId>,
}

/// One undoable change.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub(crate) patch: Patch,
    pub(crate) description: &'static str,
    /// The selection on the side of the change this step returns to.
    pub(crate) selection: Selection,
    /// The revision on the side of the change this step returns to.
    pub(crate) revision: u64,
}

impl Step {
    /// A step for a change about to start from `selection` and `revision`.
    pub(crate) fn new(description: &'static str, selection: Selection, revision: u64) -> Self {
        Self {
            patch: Patch::default(),
            description,
            selection,
            revision,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    coalesce: Option<CoalesceKey>,
}

impl History {
    /// The patch a change with `key` writes to: the last step's while the
    /// change continues its coalescing run, or else a new step's, made by
    /// `start`.
    pub(crate) fn patch_for(
        &mut self,
        key: Option<CoalesceKey>,
        start: impl FnOnce() -> Step,
    ) -> &mut Patch {
        let continues = key.is_some() && key == self.coalesce && !self.undo.is_empty();
        if !continues {
            self.push(start());
            self.coalesce = key;
        }
        &mut self.undo.back_mut().expect("a step was just pushed").patch
    }

    /// Adds a finished step, such as a batch's, dropping what was undone.
    pub(crate) fn push(&mut self, step: Step) {
        self.coalesce = None;
        self.redo.clear();
        self.undo.push_back(step);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.pop_front();
        }
    }

    /// Ends the current coalescing run, so the next change starts a new step.
    pub(crate) fn break_coalescing(&mut self) {
        self.coalesce = None;
    }

    /// Reverses the last step on `dataset`. Returns the selection and
    /// revision to go back to, and the step's description; `current` is the
    /// selection and revision to come back to on redo.
    pub(crate) fn undo(
        &mut self,
        dataset: &mut Dataset,
        current: (Selection, u64),
    ) -> Option<(Selection, u64, &'static str)> {
        let step = self.undo.pop_back()?;
        step.patch.undo(dataset);
        let step = self.swap_side(step, current);
        let back = (step.0, step.1, step.2.description);
        self.redo.push(step.2);
        Some(back)
    }

    /// Replays the last undone step on `dataset`, like [`Self::undo`].
    pub(crate) fn redo(
        &mut self,
        dataset: &mut Dataset,
        current: (Selection, u64),
    ) -> Option<(Selection, u64, &'static str)> {
        let step = self.redo.pop()?;
        step.patch.redo(dataset);
        let step = self.swap_side(step, current);
        let back = (step.0, step.1, step.2.description);
        self.undo.push_back(step.2);
        Some(back)
    }

    /// Gives `step` the selection and revision of the side just left, and
    /// returns those of the side to restore.
    fn swap_side(&mut self, mut step: Step, current: (Selection, u64)) -> (Selection, u64, Step) {
        self.coalesce = None;
        let target = (step.selection, step.revision);
        (step.selection, step.revision) = current;
        (target.0, target.1, step)
    }

    pub(crate) fn undo_description(&self) -> Option<&'static str> {
        self.undo.back().map(|step| step.description)
    }

    pub(crate) fn redo_description(&self) -> Option<&'static str> {
        self.redo.last().map(|step| step.description)
    }

    /// How many records all steps hold together.
    #[cfg(test)]
    pub(crate) fn records(&self) -> usize {
        self.undo
            .iter()
            .chain(&self.redo)
            .map(|step| step.patch.records())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(revision: u64) -> Step {
        Step::new("Draw box", Selection::default(), revision)
    }

    #[test]
    fn coalesces_only_matching_keys() {
        let mut history = History::default();
        let key = Some(CoalesceKey::ProjectName);
        history.patch_for(key, || step(0));
        history.patch_for(key, || step(1));
        assert_eq!(history.undo.len(), 1);

        history.patch_for(None, || step(2));
        assert_eq!(history.undo.len(), 2);

        history.patch_for(key, || step(3));
        history.break_coalescing();
        history.patch_for(key, || step(4));
        assert_eq!(history.undo.len(), 4);
    }

    #[test]
    fn new_change_clears_redo() {
        let mut history = History::default();
        let mut dataset = Dataset::new("demo");
        history.patch_for(None, || step(0));
        history
            .undo(&mut dataset, (Selection::default(), 1))
            .unwrap();
        assert_eq!(history.redo_description(), Some("Draw box"));

        history.patch_for(None, || step(1));
        assert_eq!(history.redo_description(), None);
    }

    #[test]
    fn caps_history_length() {
        let mut history = History::default();
        for revision in 0..(HISTORY_LIMIT as u64 + 10) {
            history.patch_for(None, || step(revision));
        }
        assert_eq!(history.undo.len(), HISTORY_LIMIT);
        assert_eq!(history.undo[0].revision, 10);
    }
}
