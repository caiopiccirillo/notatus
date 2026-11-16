//! The one way `UiState` writes to its dataset.
//!
//! A [`Change`] wraps the dataset for the length of one edit and offers the
//! few operations edits are made of: adding, removing, and updating records,
//! and renaming the project. Keeping every write behind it means each edit's
//! effect on the dataset is known exactly.

use notatus_core::{AnnotationRecord, AssetRecord, ClassificationRecord, Dataset, Label};

/// A kind of record the dataset keeps in a list.
pub(super) trait Records: Clone + Sized {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self>;
}

impl Records for Label {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self> {
        &mut dataset.labels
    }
}

impl Records for AssetRecord {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self> {
        &mut dataset.assets
    }
}

impl Records for AnnotationRecord {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self> {
        &mut dataset.annotations
    }
}

impl Records for ClassificationRecord {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self> {
        &mut dataset.classifications
    }
}

/// Writes to the dataset during one edit.
pub(super) struct Change<'a> {
    pub(super) dataset: &'a mut Dataset,
}

impl Change<'_> {
    /// Adds `record` at the end of its list.
    pub(super) fn push<T: Records>(&mut self, record: T) {
        T::list(self.dataset).push(record);
    }

    /// Removes and returns the record at `index` in its list.
    pub(super) fn remove<T: Records>(&mut self, index: usize) -> T {
        T::list(self.dataset).remove(index)
    }

    /// Removes every record `keep` rejects. Returns how many went.
    pub(super) fn retain<T: Records>(&mut self, mut keep: impl FnMut(&T) -> bool) -> usize {
        let list = T::list(self.dataset);
        let before = list.len();
        list.retain(|record| keep(record));
        before - list.len()
    }

    /// Edits the record at `index` in place.
    pub(super) fn update<T: Records>(&mut self, index: usize, edit: impl FnOnce(&mut T)) {
        edit(&mut T::list(self.dataset)[index]);
    }

    pub(super) fn rename_project(&mut self, name: String) {
        self.dataset.rename_project(name);
    }
}
