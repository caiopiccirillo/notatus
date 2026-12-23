//! The renderer-independent state of an open project: the dataset, what
//! is selected, undo history, and whether there are unsaved changes.
//!
//! Every change to the dataset goes through a `UiState` method, which
//! validates it, records an undo step, and marks the project dirty.

mod annotations;
mod change;
mod classifications;
mod error;
mod history;
mod index;
mod labels;
mod media;
mod review;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod undo_tests;

pub use error::UiMutationError;
pub use history::CoalesceKey;
pub use index::DatasetIndex;
pub use review::{ModelPredictionSummary, ReviewFilter};

use change::Change;
use history::{History, Selection, Step};
use index::CachedIndex;
use notatus_core::{AnnotationId, AssetId, Dataset, LabelId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AnnotationTool {
    Select,
    DrawBox,
    DrawPolygon,
}

impl AnnotationTool {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::DrawBox => "Draw Box",
            Self::DrawPolygon => "Draw Polygon",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemovalSummary {
    pub annotations: usize,
    pub classifications: usize,
}

/// The fields are private so that every change goes through a method that
/// records undo history and tracks unsaved changes; read them through the
/// accessors.
#[derive(Clone, Debug)]
pub struct UiState {
    dataset: Dataset,
    active_tool: AnnotationTool,
    selected_asset: Option<AssetId>,
    selected_annotation: Option<AnnotationId>,
    /// The label new shapes get, and the selected annotation's label.
    selected_label: Option<LabelId>,
    /// Which drafts the review queue visits. Not part of undo.
    review_filter: ReviewFilter,
    revision: u64,
    saved_revision: u64,
    history: History,
    /// The step a running [`UiState::batch`] collects changes into.
    batch: Option<Step>,
    /// Built on first read after a change; see [`UiState::index`].
    index: std::cell::RefCell<Option<CachedIndex>>,
}

/// A revision no state in this process has used.
fn fresh_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Which way to step through media or annotations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Previous,
    Next,
}

impl UiState {
    fn with_dataset(dataset: Dataset) -> Self {
        let revision = fresh_revision();
        Self {
            dataset,
            active_tool: AnnotationTool::Select,
            selected_asset: None,
            selected_annotation: None,
            selected_label: None,
            review_filter: ReviewFilter::default(),
            revision,
            saved_revision: revision,
            history: History::default(),
            batch: None,
            index: Default::default(),
        }
    }

    pub fn dataset(&self) -> &Dataset {
        &self.dataset
    }

    pub fn active_tool(&self) -> AnnotationTool {
        self.active_tool
    }

    pub fn selected_asset(&self) -> Option<AssetId> {
        self.selected_asset
    }

    pub fn selected_annotation(&self) -> Option<AnnotationId> {
        self.selected_annotation
    }

    pub fn selected_label(&self) -> Option<LabelId> {
        self.selected_label
    }

    /// True when the dataset differs from the last saved revision.
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// Clears the active label. The app keeps one active while labels exist;
    /// only tests need a project in the state between.
    #[cfg(test)]
    pub(crate) fn clear_selected_label(&mut self) {
        self.selected_label = None;
    }

    /// Identifies the current dataset contents. Revisions are unique across
    /// every state in the process and undo restores earlier ones, so equal
    /// revisions mean equal datasets, even across projects.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Applies `edit` to the dataset as one undoable change, or as part of
    /// the current coalescing run or batch, and moves to a fresh revision.
    /// Call once validation has passed; every dataset write goes through here.
    fn change<R>(
        &mut self,
        description: &'static str,
        key: Option<CoalesceKey>,
        edit: impl FnOnce(&mut Change<'_>) -> R,
    ) -> R {
        let selection = self.selection();
        let revision = self.revision;
        self.revision = fresh_revision();
        let patch = match &mut self.batch {
            Some(step) => &mut step.patch,
            None => self
                .history
                .patch_for(key, || Step::new(description, selection, revision)),
        };
        edit(&mut Change {
            dataset: &mut self.dataset,
            patch,
        })
    }

    /// Runs several mutations as one undo step. A batch inside another
    /// joins the outer one.
    pub fn batch<R>(&mut self, description: &'static str, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.batch.is_some() {
            return f(self);
        }
        self.batch = Some(Step::new(description, self.selection(), self.revision));
        let result = f(self);
        let step = self.batch.take().expect("the batch started above");
        if !step.patch.is_empty() {
            self.history.push(step);
        }
        result
    }

    /// Ends the current run of coalesced edits, such as one drag gesture.
    pub fn break_history_coalescing(&mut self) {
        self.history.break_coalescing();
    }

    pub fn undo_description(&self) -> Option<&'static str> {
        self.history.undo_description()
    }

    pub fn redo_description(&self) -> Option<&'static str> {
        self.history.redo_description()
    }

    /// Restores the state before the last change. Returns its description.
    pub fn undo(&mut self) -> Option<&'static str> {
        let current = (self.selection(), self.revision);
        let (selection, revision, description) = self.history.undo(&mut self.dataset, current)?;
        self.restore(selection, revision);
        Some(description)
    }

    /// Reapplies the last undone change. Returns its description.
    pub fn redo(&mut self) -> Option<&'static str> {
        let current = (self.selection(), self.revision);
        let (selection, revision, description) = self.history.redo(&mut self.dataset, current)?;
        self.restore(selection, revision);
        Some(description)
    }

    fn selection(&self) -> Selection {
        Selection {
            asset: self.selected_asset,
            annotation: self.selected_annotation,
            label: self.selected_label,
        }
    }

    /// Returns to a selection and revision after undo or redo has changed
    /// the dataset back to match them.
    fn restore(&mut self, selection: Selection, revision: u64) {
        self.selected_asset = selection.asset;
        self.selected_annotation = selection.annotation;
        self.selected_label = selection.label;
        self.revision = revision;
    }

    #[tracing::instrument(level = "debug", skip_all, fields(name = tracing::field::Empty))]
    pub fn new_project(name: impl Into<String>) -> Self {
        let name = name.into();
        tracing::debug!(name, "creating new project");
        Self::with_dataset(Dataset::new(name))
    }

    #[tracing::instrument(level = "debug", skip_all, fields(
        project_name = %dataset.manifest.project.name,
        labels = dataset.labels.len(),
        assets = dataset.assets.len(),
        annotations = dataset.annotations.len(),
    ))]
    pub fn from_dataset(dataset: Dataset) -> Result<Self, UiMutationError> {
        dataset.validate()?;
        tracing::debug!("loading dataset into UI state");
        let mut state = Self::with_dataset(dataset);
        state.selected_asset = state.dataset.assets.first().map(|asset| asset.id);
        state.selected_label = state.dataset.labels.first().map(|label| label.id);
        Ok(state)
    }

    #[tracing::instrument(level = "trace", skip_all, fields(tool = ?tool))]
    pub fn set_tool(&mut self, tool: AnnotationTool) {
        tracing::trace!(tool = %tool.display_name(), "tool changed");
        self.active_tool = tool;
    }

    pub fn mark_saved(&mut self) {
        tracing::trace!("marking dataset as saved");
        self.saved_revision = self.revision;
    }

    /// Makes the dataset count as unsaved whatever is undone, for one that
    /// was restored rather than opened.
    pub(crate) fn mark_never_saved(&mut self) {
        self.saved_revision = u64::MAX;
    }

    /// Marks a specific revision as saved, for saves that finish after more
    /// edits were made.
    pub fn mark_revision_saved(&mut self, revision: u64) {
        self.saved_revision = revision;
    }

    #[tracing::instrument(level = "debug", skip_all, fields(name = tracing::field::Empty))]
    pub fn rename_project(&mut self, name: impl Into<String>) -> Result<(), UiMutationError> {
        let name = name.into();
        if name.trim().is_empty() {
            tracing::warn!("attempted to rename project to empty name");
            return Err(UiMutationError::EmptyProjectName);
        }

        tracing::debug!(name, "renaming project");
        self.change("Rename project", Some(CoalesceKey::ProjectName), |change| {
            change.rename_project(name)
        });
        Ok(())
    }
}
