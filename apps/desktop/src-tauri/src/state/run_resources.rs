use std::sync::Arc;

use app_services::import::StructureRunCapabilityPort;
use structure_runtime::evidence_lineage_service::EvidenceLineageService;
use structure_runtime::runs::StructureRunControlService;
use structure_runtime::runs::StructureRunQueryService;

use super::{AppState, TaskManager};

impl AppState {
    pub(crate) fn task_manager(&self) -> &Arc<TaskManager> {
        &self.task_manager
    }

    pub(crate) fn structure_run_queries(&self) -> &Arc<StructureRunQueryService> {
        &self.structure_run_queries
    }

    pub(crate) fn structure_run_controls(&self) -> &Arc<StructureRunControlService> {
        &self.structure_run_controls
    }

    pub(crate) fn structure_run_capabilities(&self) -> &Arc<StructureRunCapabilityPort> {
        &self.structure_run_capabilities
    }

    pub(crate) fn evidence_lineage(&self) -> &Arc<EvidenceLineageService> {
        &self.evidence_lineage
    }

    pub(crate) fn ledger(&self) -> &Arc<app_services::investigation::LedgerService> {
        &self.ledger
    }
}
