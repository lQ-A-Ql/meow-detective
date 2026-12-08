use prost::Message;

use super::{model, wire, CommandError};

macro_rules! response {
    ($name:ident, $model:ty, $response:ident, $result:ident) => {
        pub fn $name(value: Result<$model, CommandError>) -> Vec<u8> {
            wire::$response {
                result: Some(match value.and_then(TryInto::try_into) {
                    Ok(value) => wire::$result::Result::Value(value),
                    Err(error) => wire::$result::Result::Error(crate::rpc::error(error)),
                }),
            }
            .encode_to_vec()
        }
    };
}

response!(
    system_info,
    model::AnalysisSystemInfoDto,
    SystemInfoResponse,
    system_info_response
);
response!(
    android_device,
    model::AndroidDeviceInfoDto,
    AndroidDeviceInfoResponse,
    android_device_info_response
);
response!(
    android_packages,
    model::AndroidPackageSummaryDto,
    AndroidPackageSummaryResponse,
    android_package_summary_response
);
response!(
    classification,
    model::EvidenceClassificationSummaryDto,
    EvidenceClassificationSummaryResponse,
    evidence_classification_summary_response
);
response!(
    registry_summary,
    model::RegistryExtractionSummaryDto,
    RegistryExtractionSummaryResponse,
    registry_extraction_summary_response
);
response!(
    registry_structured,
    model::RegistryStructuredSummaryDto,
    RegistryStructuredSummaryResponse,
    registry_structured_summary_response
);
response!(
    browser_summary,
    model::BrowserHistorySummaryDto,
    BrowserHistorySummaryResponse,
    browser_history_summary_response
);
response!(
    email_summary,
    model::EmailExtractionSummaryDto,
    EmailExtractionSummaryResponse,
    email_extraction_summary_response
);
response!(
    evtx_summary,
    model::EvtxEventSummaryDto,
    EvtxEventSummaryResponse,
    evtx_event_summary_response
);
response!(
    linux_summary,
    model::LinuxArtifactSummaryDto,
    LinuxArtifactSummaryResponse,
    linux_artifact_summary_response
);
response!(
    linux_events,
    Vec<model::LinuxEvidenceEventDto>,
    LinuxEvidenceEventsResponse,
    linux_evidence_events_response
);
response!(
    linux_set,
    model::LinuxEvidenceSetSummaryDto,
    LinuxEvidenceSetSummaryResponse,
    linux_evidence_set_summary_response
);
response!(
    linux_sets,
    Vec<model::LinuxEvidenceSetListItemDto>,
    LinuxEvidenceSetsResponse,
    linux_evidence_sets_response
);
response!(
    kubernetes_summary,
    model::KubernetesClusterSummaryDto,
    KubernetesClusterSummaryResponse,
    kubernetes_cluster_summary_response
);
response!(
    plugin_modules,
    Vec<model::PluginModuleDto>,
    PluginModulesResponse,
    plugin_modules_response
);
response!(
    plugin_entries,
    model::PluginFamilyEntriesDto,
    PluginFamilyEntriesResponse,
    plugin_family_entries_response
);
response!(
    governance_snapshot,
    model::V3GovernanceSnapshotDto,
    GovernanceSnapshotResponse,
    governance_snapshot_response
);
response!(
    case_overview,
    model::CaseOverviewSnapshotDto,
    CaseOverviewResponse,
    case_overview_response
);
