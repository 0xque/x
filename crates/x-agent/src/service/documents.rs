//! Exact, reviewed native document operations at the service boundary.

use super::*;
use crate::documents::{Command, Review};

impl Service {
    pub(super) fn prepare_document(&self, command: &Command) -> Result<Review, String> {
        Review::prepare(command, &self.workflow_config().home)
    }

    pub(super) fn execute_document(
        &self,
        review: Option<&Review>,
        stop: &Cancellation,
    ) -> Result<tools::ExecutionOutcome, String> {
        let review = review.ok_or("Document actions require exact reviewed local targets")?;
        let result = review.run(&self.workflow_config().home, stop)?;
        Ok(tools::ExecutionOutcome::observed(
            result,
            tools::EffectEvidence::LocalDocumentObservation,
        ))
    }
}
