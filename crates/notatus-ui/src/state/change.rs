//! The one way `UiState` writes to its dataset, and the record of what each
//! write did.
//!
//! A [`Change`] wraps the dataset for the length of one edit and offers the
//! few operations edits are made of: adding, removing, and updating records,
//! and renaming the project. Each operation is logged in a [`Patch`] with the
//! records it touched, which is all undo needs: undoing replays the patch
//! backwards, redoing replays it forwards. The rest of the dataset is never
//! copied.

use notatus_core::{
    AnnotationRecord, AssetRecord, ClassificationRecord, Dataset, Label, ProjectManifest,
};

/// One operation on a list of records.
#[derive(Clone, Debug)]
pub(super) enum ListOp<T> {
    Insert {
        index: usize,
        record: T,
    },
    /// Records removed in one pass, by their positions before removal, in
    /// ascending order.
    Remove {
        removed: Vec<(usize, T)>,
    },
    Replace {
        index: usize,
        before: T,
        after: T,
    },
}

impl<T: Clone> ListOp<T> {
    fn redo(&self, list: &mut Vec<T>) {
        match self {
            Self::Insert { index, record } => list.insert(*index, record.clone()),
            Self::Remove { removed } => remove_positions(list, removed),
            Self::Replace { index, after, .. } => list[*index] = after.clone(),
        }
    }

    fn undo(&self, list: &mut Vec<T>) {
        match self {
            Self::Insert { index, .. } => {
                list.remove(*index);
            }
            Self::Remove { removed } => restore_positions(list, removed),
            Self::Replace { index, before, .. } => list[*index] = before.clone(),
        }
    }

    #[cfg(test)]
    fn records(&self) -> usize {
        match self {
            Self::Insert { .. } => 1,
            Self::Remove { removed } => removed.len(),
            Self::Replace { .. } => 2,
        }
    }
}

/// Removes the records at `removed`'s positions in one pass.
fn remove_positions<T>(list: &mut Vec<T>, removed: &[(usize, T)]) {
    if let [(index, _)] = removed {
        list.remove(*index);
        return;
    }
    let mut gone = removed.iter().map(|(index, _)| *index).peekable();
    let mut position = 0;
    list.retain(|_| {
        let keep = gone.next_if_eq(&position).is_none();
        position += 1;
        keep
    });
}

/// Puts `removed`'s records back at their positions in one pass.
fn restore_positions<T: Clone>(list: &mut Vec<T>, removed: &[(usize, T)]) {
    if let [(index, record)] = removed {
        list.insert(*index, record.clone());
        return;
    }
    let mut kept = std::mem::take(list).into_iter();
    let mut removed = removed.iter().peekable();
    let total = kept.len() + removed.len();
    list.reserve(total);
    for position in 0..total {
        match removed.next_if(|(index, _)| *index == position) {
            Some((_, record)) => list.push(record.clone()),
            None => list.extend(kept.next()),
        }
    }
}

/// One operation on the dataset.
#[derive(Clone, Debug)]
pub(super) enum Op {
    Labels(ListOp<Label>),
    Assets(ListOp<AssetRecord>),
    Annotations(ListOp<AnnotationRecord>),
    Classifications(ListOp<ClassificationRecord>),
    Manifest {
        before: Box<ProjectManifest>,
        after: Box<ProjectManifest>,
    },
}

impl Op {
    fn redo(&self, dataset: &mut Dataset) {
        match self {
            Self::Labels(op) => op.redo(&mut dataset.labels),
            Self::Assets(op) => op.redo(&mut dataset.assets),
            Self::Annotations(op) => op.redo(&mut dataset.annotations),
            Self::Classifications(op) => op.redo(&mut dataset.classifications),
            Self::Manifest { after, .. } => dataset.manifest = (**after).clone(),
        }
    }

    fn undo(&self, dataset: &mut Dataset) {
        match self {
            Self::Labels(op) => op.undo(&mut dataset.labels),
            Self::Assets(op) => op.undo(&mut dataset.assets),
            Self::Annotations(op) => op.undo(&mut dataset.annotations),
            Self::Classifications(op) => op.undo(&mut dataset.classifications),
            Self::Manifest { before, .. } => dataset.manifest = (**before).clone(),
        }
    }

    #[cfg(test)]
    fn records(&self) -> usize {
        match self {
            Self::Labels(op) => op.records(),
            Self::Assets(op) => op.records(),
            Self::Annotations(op) => op.records(),
            Self::Classifications(op) => op.records(),
            Self::Manifest { .. } => 2,
        }
    }
}

/// What one undo step did to the dataset, in order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Patch {
    ops: Vec<Op>,
}

impl Patch {
    pub(super) fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Replays the step's operations.
    pub(super) fn redo(&self, dataset: &mut Dataset) {
        for op in &self.ops {
            op.redo(dataset);
        }
    }

    /// Reverses the step's operations, last first.
    pub(super) fn undo(&self, dataset: &mut Dataset) {
        for op in self.ops.iter().rev() {
            op.undo(dataset);
        }
    }

    /// How many records the step holds, to check undo stays proportional to
    /// what changed.
    #[cfg(test)]
    pub(super) fn records(&self) -> usize {
        self.ops.iter().map(Op::records).sum()
    }
}

/// A kind of record the dataset keeps in a list.
pub(super) trait Records: Clone + Sized {
    fn list(dataset: &mut Dataset) -> &mut Vec<Self>;
    fn wrap(op: ListOp<Self>) -> Op;
    fn unwrap(op: &mut Op) -> Option<&mut ListOp<Self>>;
}

macro_rules! records {
    ($record:ty, $field:ident, $variant:ident) => {
        impl Records for $record {
            fn list(dataset: &mut Dataset) -> &mut Vec<Self> {
                &mut dataset.$field
            }

            fn wrap(op: ListOp<Self>) -> Op {
                Op::$variant(op)
            }

            fn unwrap(op: &mut Op) -> Option<&mut ListOp<Self>> {
                match op {
                    Op::$variant(op) => Some(op),
                    _ => None,
                }
            }
        }
    };
}

records!(Label, labels, Labels);
records!(AssetRecord, assets, Assets);
records!(AnnotationRecord, annotations, Annotations);
records!(ClassificationRecord, classifications, Classifications);

/// Writes to the dataset during one edit, logging each write in `patch`.
pub(super) struct Change<'a> {
    pub(super) dataset: &'a mut Dataset,
    pub(super) patch: &'a mut Patch,
}

impl Change<'_> {
    /// Adds `record` at the end of its list.
    pub(super) fn push<T: Records>(&mut self, record: T) {
        let list = T::list(self.dataset);
        let index = list.len();
        list.push(record.clone());
        self.patch
            .ops
            .push(T::wrap(ListOp::Insert { index, record }));
    }

    /// Removes and returns the record at `index` in its list.
    pub(super) fn remove<T: Records>(&mut self, index: usize) -> T {
        let record = T::list(self.dataset).remove(index);
        self.patch.ops.push(T::wrap(ListOp::Remove {
            removed: vec![(index, record.clone())],
        }));
        record
    }

    /// Removes every record `keep` rejects, in one pass. Returns how many
    /// went.
    pub(super) fn retain<T: Records>(&mut self, mut keep: impl FnMut(&T) -> bool) -> usize {
        let list = T::list(self.dataset);
        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(list.len());
        for (index, record) in std::mem::take(list).into_iter().enumerate() {
            if keep(&record) {
                kept.push(record);
            } else {
                removed.push((index, record));
            }
        }
        *list = kept;
        let count = removed.len();
        if count > 0 {
            self.patch.ops.push(T::wrap(ListOp::Remove { removed }));
        }
        count
    }

    /// Edits the record at `index` in place. Repeated edits of one record,
    /// like the moves of a drag, fold into one operation.
    pub(super) fn update<T: Records>(&mut self, index: usize, edit: impl FnOnce(&mut T)) {
        let record = &mut T::list(self.dataset)[index];
        let before = record.clone();
        edit(record);
        let after = record.clone();
        if let Some(ListOp::Replace {
            index: last,
            after: last_after,
            ..
        }) = self.patch.ops.last_mut().and_then(T::unwrap)
            && *last == index
        {
            *last_after = after;
            return;
        }
        self.patch.ops.push(T::wrap(ListOp::Replace {
            index,
            before,
            after,
        }));
    }

    pub(super) fn rename_project(&mut self, name: String) {
        self.edit_manifest(|dataset| dataset.rename_project(name));
    }

    /// Runs an edit that touches only the manifest. Repeated edits, like the
    /// letters of a name, fold into one operation.
    pub(super) fn edit_manifest(&mut self, edit: impl FnOnce(&mut Dataset)) {
        let before = self.dataset.manifest.clone();
        edit(self.dataset);
        let after = self.dataset.manifest.clone();
        if let Some(Op::Manifest {
            after: last_after, ..
        }) = self.patch.ops.last_mut()
        {
            **last_after = after;
            return;
        }
        self.patch.ops.push(Op::Manifest {
            before: Box::new(before),
            after: Box::new(after),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_and_restoring_positions_round_trips() {
        let original: Vec<u32> = (0..10).collect();
        for removed_positions in [
            vec![],
            vec![0],
            vec![9],
            vec![0, 3, 4, 9],
            (0..10).collect(),
        ] {
            let removed: Vec<_> = removed_positions
                .iter()
                .map(|&index| (index, original[index]))
                .collect();
            let mut list = original.clone();
            remove_positions(&mut list, &removed);
            let expected: Vec<_> = original
                .iter()
                .copied()
                .filter(|value| !removed_positions.contains(&(*value as usize)))
                .collect();
            assert_eq!(list, expected);
            restore_positions(&mut list, &removed);
            assert_eq!(list, original);
        }
    }
}
