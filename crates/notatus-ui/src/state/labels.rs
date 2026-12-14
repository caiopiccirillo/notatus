//! Creating, renaming, coloring, and removing labels.

use super::history::CoalesceKey;
use super::{RemovalSummary, UiMutationError, UiState};
use notatus_core::{AnnotationRecord, ClassificationRecord, Label, LabelId};

impl UiState {
    #[tracing::instrument(level = "debug", skip_all, fields(name = tracing::field::Empty))]
    pub fn add_label(&mut self, name: impl Into<String>) -> LabelId {
        let label = Label::new(name);
        let label_id = label.id;
        self.change("Create label", None, |change| change.push(label));
        self.selected_label = Some(label_id);
        tracing::debug!(label_id = %label_id, "label added via UI");
        label_id
    }

    #[tracing::instrument(level = "debug", skip_all, fields(label_id = %label_id))]
    pub fn select_label(&mut self, label_id: LabelId) -> Result<(), UiMutationError> {
        if self.dataset.label_by_id(label_id).is_none() {
            tracing::warn!(%label_id, "selected missing label");
            return Err(UiMutationError::MissingLabel { label_id });
        }

        self.selected_label = Some(label_id);
        self.selected_annotation = None;
        Ok(())
    }

    #[tracing::instrument(level = "debug", skip_all, fields(label_id = %label_id, name = tracing::field::Empty))]
    pub fn update_label_name(
        &mut self,
        label_id: LabelId,
        name: impl Into<String>,
    ) -> Result<(), UiMutationError> {
        let name = name.into();
        if name.trim().is_empty() {
            tracing::warn!(%label_id, "attempted to set empty label name");
            return Err(UiMutationError::EmptyLabelName { label_id });
        }

        let index = self.label_index(label_id)?;
        self.change(
            "Rename label",
            Some(CoalesceKey::LabelName(label_id)),
            |change| change.update(index, |label: &mut Label| label.name = name),
        );
        Ok(())
    }

    #[tracing::instrument(level = "debug", skip_all, fields(label_id = %label_id))]
    pub fn update_label_color(
        &mut self,
        label_id: LabelId,
        color: Option<String>,
    ) -> Result<(), UiMutationError> {
        let index = self.label_index(label_id)?;
        if self.dataset.labels[index].color == color {
            return Ok(());
        }
        self.change(
            "Change label color",
            Some(CoalesceKey::LabelColor(label_id)),
            |change| change.update(index, |label: &mut Label| label.color = color),
        );
        Ok(())
    }

    pub(super) fn label_index(&self, label_id: LabelId) -> Result<usize, UiMutationError> {
        self.dataset
            .labels
            .iter()
            .position(|label| label.id == label_id)
            .ok_or(UiMutationError::MissingLabel { label_id })
    }

    #[tracing::instrument(level = "debug", skip_all, fields(label_id = %label_id))]
    pub fn remove_label(&mut self, label_id: LabelId) -> Result<RemovalSummary, UiMutationError> {
        let label_index = self
            .dataset
            .labels
            .iter()
            .position(|label| label.id == label_id)
            .ok_or(UiMutationError::MissingLabel { label_id })?;

        let selected_annotation_removed = self.selected_annotation.is_some_and(|annotation_id| {
            self.dataset
                .annotations
                .iter()
                .any(|annotation| annotation.id == annotation_id && annotation.label_id == label_id)
        });
        let summary = self.change("Delete label", None, |change| {
            change.remove::<Label>(label_index);
            RemovalSummary {
                annotations: change
                    .retain(|annotation: &AnnotationRecord| annotation.label_id != label_id),
                classifications: change.retain(|classification: &ClassificationRecord| {
                    classification.label_id != label_id
                }),
            }
        });

        if self.review_filter.label == Some(label_id) {
            self.review_filter.label = None;
        }
        if self.selected_label == Some(label_id) {
            self.selected_label = self.dataset.labels.first().map(|label| label.id);
        }
        if selected_annotation_removed {
            self.selected_annotation = None;
        }

        tracing::info!(label_id = %label_id, removed_annotations = summary.annotations, removed_classifications = summary.classifications, "label removed");
        Ok(summary)
    }
}
