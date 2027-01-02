use evidence_lineage::{LineagePublicationError, RecoveredLineage};
use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator,
    lineage_completion::{self, PageAdvance},
    RuntimeError,
};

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
        allow_resident_target_bypass: bool,
    ) -> Result<PageAdvance, RuntimeError> {
        let _scope = self.permit.pool().enter();
        let key = self.lineage.binding().work_key.clone();
        let result = lineage_completion::drain_for_coordinator(
            &mut runtime.start,
            &mut runtime.readiness,
            &runtime.resources,
            &key,
            "investigation",
            &mut self.lineage,
            &mut runtime.projection,
            false,
            allow_resident_target_bypass,
        );
        match result {
            Ok(lineage_completion::AdmittedAdvance::Deferred) => Ok(PageAdvance::Busy),
            Ok(lineage_completion::AdmittedAdvance::Advanced) => Ok(PageAdvance::Advanced),
            Ok(lineage_completion::AdmittedAdvance::Complete) => Ok(PageAdvance::Complete),
            Ok(lineage_completion::AdmittedAdvance::Expired) => {
                self.lineage
                    .record_investigation_failure(runtime.start.connection)?;
                tracing::warn!(work_key = %key, "Investigation projection admission expired");
                Ok(PageAdvance::Complete)
            }
            Err(RuntimeError::Lineage(LineagePublicationError::Database(error))) => {
                self.lineage
                    .record_investigation_failure(runtime.start.connection)?;
                tracing::warn!(%error, "Investigation projection remains pending recovery");
                Ok(PageAdvance::Complete)
            }
            Err(error) => Err(error),
        }
    }
}
