use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator,
    lineage_completion::{self, PageAdvance},
    RuntimeError,
};
use crate::evidence_lineage::{LineagePublicationError, RecoveredLineage};

pub(super) struct PendingInvestigation {
    lineage: RecoveredLineage,
    permit: Workspace,
}

impl PendingInvestigation {
    pub(super) fn new(lineage: RecoveredLineage, permit: Workspace) -> Self {
        Self { lineage, permit }
    }

    pub(super) fn advance(
        &mut self,
        runtime: &mut Coordinator<'_>,
    ) -> Result<PageAdvance, RuntimeError> {
        let _scope = self.permit.pool().enter();
        let result = lineage_completion::drain_page(
            &mut runtime.start,
            &mut self.lineage,
            &mut runtime.projection,
            false,
        );
        match result {
            Err(RuntimeError::Lineage(LineagePublicationError::Database(error))) => {
                self.lineage
                    .record_investigation_failure(runtime.start.connection)?;
                tracing::warn!(%error, "Investigation projection remains pending recovery");
                Ok(PageAdvance::Complete)
            }
            result => result,
        }
    }
}
