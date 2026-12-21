mod error;
mod query;
mod submission;

use std::sync::Arc;

use domain::{analysis_query::requests::PluginRunRequest, structure::RunReference, JobId};
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;
use source_kernel::task_runtime::TaskPriority;
use source_kernel::task_runtime::TaskScope;
use structure_runtime::runs::schedule_owned_run;
use structure_runtime::runs::OwnedRunSchedule;
use structure_runtime::runs::RunTaskDispatch;
use structure_runtime::structure_runtime::RuntimeCapabilityPort;

pub use crate::governance::get_v2_governance_snapshot_for_case_read_only as get_case_governance_baseline_read_only;
pub use crate::v3_governance_service::{
    get_case_overview_snapshot_for_case, get_case_overview_snapshot_for_case_read_only,
    get_v3_governance_snapshot_for_case as get_case_governance_snapshot,
    get_v3_governance_snapshot_for_case_read_only as get_case_governance_snapshot_read_only,
    V3GovernanceError as CaseGovernanceSnapshotError,
};
pub use analysis_core::analysis_service::{
    get_source_browser_summary, get_source_email_summary, get_source_evtx_summary,
    get_source_linux_summary, get_source_plugin_family_entries, get_source_plugin_modules,
    get_source_registry_structured_summary, get_source_registry_summary,
};
pub use analysis_core::registry_browser_service::{
    close_hive, list_hives, list_subkeys, list_values, locate_search_hit, open_hive,
    read_value_range, resolve_key, search_hive, search_hive_with_cancel, task_input_for_session,
    RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry,
};
pub use analysis_plugins::plugin_action_service::{list_plugin_actions, PluginActionError};
pub use error::AnalysisError;
pub use query::{
    get_file_classification_board, get_linux_evidence_events, get_linux_evidence_set_summary,
    get_source_android_device_info, get_source_android_package_summary,
    get_source_evidence_summary, get_source_kubernetes_cluster_summary, get_source_system_info,
    list_linux_evidence_sets, AnalysisSourceReadRuntime,
};

#[derive(Default)]
pub struct AnalysisService;

impl AnalysisService {
    pub fn new() -> Self {
        Self
    }

    pub fn start(
        &self,
        active: &ActiveCase,
        request: PluginRunRequest,
        tasks: &TaskManager,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference, AnalysisError> {
        if request.capture.source.case_id != active.meta.id.0 {
            return Err(AnalysisError::ForeignCase);
        }
        let mut connection = source_kernel::source_db::open_existing_case_db(&active.db_path())?;
        let run = submission::submit(&mut connection, &active.case_root, &request)?;
        let owner = &run.run.registration.owner;
        let job = run
            .run
            .registration
            .job_id
            .as_ref()
            .map(|job| JobId(job.clone()))
            .ok_or(AnalysisError::MissingJob)?;
        Ok(schedule_owned_run(
            tasks,
            OwnedRunSchedule {
                connection: &mut connection,
                case_root: &active.case_root,
                owner,
                job: &job,
                capabilities,
                dispatch: RunTaskDispatch::Queued {
                    scope: TaskScope::data_source(
                        &active.meta.id.0,
                        &request.capture.source.source_id,
                        format!(
                            "structure-processing|{}|{}|plugins",
                            active.meta.id.0, request.capture.source.source_id
                        ),
                    ),
                    priority: TaskPriority::Interactive,
                },
            },
        )?
        .reference)
    }
}

pub use crate::artifact_service::{
    get_artifact_families_for_case, get_artifact_families_from_db, get_artifact_family_counts,
    get_artifact_family_counts_for_case, get_artifact_row_by_id_for_case,
    get_artifact_rows_for_case, get_artifact_rows_from_db, get_artifact_rows_page_for_case,
    get_artifact_rows_page_with_cursor_for_case, ArtifactServiceError,
};

pub use crate::timeline_service::acquire_rebuild_guard;
pub use crate::timeline_service::count_timeline_events_for_case;
pub use crate::timeline_service::get_timeline_event_by_id_for_case;
pub use crate::timeline_service::get_timeline_facets_for_case;
pub use crate::timeline_service::get_timeline_projection_status;
pub use crate::timeline_service::query_timeline;
pub use crate::timeline_service::query_timeline_aggregated;
pub use crate::timeline_service::query_timeline_filtered;
pub use crate::timeline_service::query_timeline_filtered_for_case;
pub use crate::timeline_service::query_timeline_filtered_for_case_instrumented;
pub use crate::timeline_service::query_timeline_filtered_instrumented;
pub use crate::timeline_service::query_timeline_for_case;
pub use crate::timeline_service::query_timeline_for_case_instrumented;
pub use crate::timeline_service::query_timeline_instrumented;
pub use crate::timeline_service::rebuild_timeline_projection;
pub use crate::timeline_service::rebuild_timeline_projection_with_progress;
pub use crate::timeline_service::InstrumentedPage;
pub use crate::timeline_service::TimelineProjectionPolicy;
pub use crate::timeline_service::TimelineQuery;
pub use crate::timeline_service::TimelineServiceError;
pub use structure_runtime::runs::materialize_file_activity;
pub use structure_runtime::runs::materialize_file_activity_unknown;
pub use structure_runtime::runs::materialize_file_activity_unknown_with_cancel;
pub use structure_runtime::runs::materialize_file_activity_unknown_with_cancel_and_identity;
pub use structure_runtime::runs::materialize_file_activity_with_identity;
pub use structure_runtime::runs::materialize_file_activity_with_identity_and_policy;
pub use structure_runtime::runs::materialize_file_activity_with_policy;
pub use structure_runtime::runs::TimelineProjectionError;
pub use structure_runtime::runs::TimelineProjectionStats;
pub use structure_runtime::runs::TimelineWriteTimings;

pub use crate::correlation::{
    get_correlation_snapshot, get_correlation_snapshot_for_case,
    get_correlation_snapshot_read_only, get_correlation_snapshot_read_only_for_case,
    invalidate_correlation_cache, rebuild_correlation_snapshot_for_case, CorrelationError,
};

pub use crate::entity_resolution::{
    EntityMergeEngine, EntityRelationship, EntityRelationshipEngine, EntityResolutionError,
    RelationshipType, ResolvedEntity,
};
