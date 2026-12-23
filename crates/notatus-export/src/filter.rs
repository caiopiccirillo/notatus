use notatus_core::{
    AnnotationRecord, AnnotationSource, ClassificationRecord, ReviewPolicy, ReviewState,
};
use std::collections::BTreeSet;

/// Which annotations and image labels an export includes.
#[derive(Clone, Debug)]
pub struct AnnotationFilter {
    review_states: BTreeSet<ReviewState>,
    /// Leaves out the drafts this policy still wants reviewed.
    reviewed: Option<ReviewPolicy>,
}

impl AnnotationFilter {
    pub fn accepted_and_reviewed() -> Self {
        Self {
            review_states: BTreeSet::from([ReviewState::Accepted, ReviewState::Reviewed]),
            reviewed: None,
        }
    }

    pub fn all_non_rejected() -> Self {
        Self {
            review_states: BTreeSet::from([
                ReviewState::Draft,
                ReviewState::Reviewed,
                ReviewState::Accepted,
            ]),
            reviewed: None,
        }
    }

    /// Every record that is not rejected and that `policy` wants no review
    /// of. Model predictions still in draft are always left out, because
    /// nobody has checked them yet and training on them would feed the model
    /// its own mistakes.
    pub fn ready_for_training(policy: ReviewPolicy) -> Self {
        Self {
            reviewed: Some(policy),
            ..Self::all_non_rejected()
        }
    }

    pub fn accepts(&self, annotation: &AnnotationRecord) -> bool {
        self.accepts_record(&annotation.source, annotation.review_state, self.reviewed)
    }

    /// Whether `annotation` is left out only until somebody reviews it.
    pub fn awaits_review(&self, annotation: &AnnotationRecord) -> bool {
        annotation.review_state == ReviewState::Draft && !self.accepts(annotation)
    }

    pub fn accepts_classification(&self, classification: &ClassificationRecord) -> bool {
        // Image labels have no review step of their own, so a second check
        // would leave out the ones people add for good.
        let policy = self.reviewed.map(|_| ReviewPolicy::ModelSuggestions);
        self.accepts_record(&classification.source, classification.review_state, policy)
    }

    fn accepts_record(
        &self,
        source: &AnnotationSource,
        review_state: ReviewState,
        policy: Option<ReviewPolicy>,
    ) -> bool {
        self.review_states.contains(&review_state)
            && !policy.is_some_and(|policy| policy.needs_review(source, review_state))
    }
}

impl Default for AnnotationFilter {
    fn default() -> Self {
        Self::accepted_and_reviewed()
    }
}
