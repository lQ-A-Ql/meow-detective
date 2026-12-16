use std::path::Path;

use domain::analysis_query::{
    BrowserHistorySummaryDto, EmailExtractionSummaryDto, EvtxEventSummaryDto, EvtxEventViewDto,
    LinuxArtifactSummaryDto, PluginFamilyEntriesDto, PluginModuleDto, RegistryExtractionSummaryDto,
    RegistryStructuredSummaryDto,
};
use domain::{CaseId, DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::CaseReadAccess;
use std::collections::BTreeMap;

use super::result_read::AnalysisResultRead;
use crate::analysis_service::capability::PLUGIN_CAPABILITY_KEY;
use crate::analysis_service::extraction::{get_plugin_family_entries, list_plugin_modules};
use crate::analysis_service::{
    get_browser_history_summary, get_email_extraction_summary, get_evtx_event_summary,
    get_linux_artifact_summary, get_linux_system_config_page, get_registry_extraction_summary,
    get_registry_structured_summary, AnalysisQuerySource, AnalysisServiceError,
};
use analysis_plugins::plugin_loader::PluginModuleMeta;
use domain::evidence_lineage::ReceiptRef;

fn open_for_capability(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    capability: &str,
) -> Result<AnalysisResultRead, AnalysisServiceError> {
    AnalysisResultRead::open(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        capability,
    )
}

pub fn get_source_registry_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    offset: u64,
    limit: u32,
) -> Result<RegistryExtractionSummaryDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "Registry",
    )?;
    get_registry_extraction_summary(&source, offset, limit)
}

pub fn get_source_registry_structured_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<RegistryStructuredSummaryDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "Registry",
    )?;
    get_registry_structured_summary(&source)
}

macro_rules! paged_summary {
    ($name:ident, $capability:literal, $return_type:ty, $query:path) => {
        pub fn $name(
            case_conn: &(impl CaseReadAccess + ?Sized),
            case_root: &Path,
            case_id: &CaseId,
            data_source_id: &DataSourceId,
            receipt: &ReceiptRef,
            offset: u64,
            limit: u32,
        ) -> Result<$return_type, AnalysisServiceError> {
            let source = open_for_capability(
                case_conn,
                case_root,
                case_id,
                data_source_id,
                receipt,
                $capability,
            )?;
            $query(&source, offset, limit)
        }
    };
}

paged_summary!(
    get_source_browser_summary,
    "BrowserHistory",
    BrowserHistorySummaryDto,
    get_browser_history_summary
);
paged_summary!(
    get_source_email_summary,
    "Email",
    EmailExtractionSummaryDto,
    get_email_extraction_summary
);
#[allow(clippy::too_many_arguments)]
pub fn get_source_evtx_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    view: Option<EvtxEventViewDto>,
    offset: u64,
    limit: u32,
) -> Result<EvtxEventSummaryDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "EventLogs",
    )?;
    get_evtx_event_summary(&source, view, offset, limit)
}
pub fn get_source_linux_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    offset: u64,
    limit: u32,
) -> Result<LinuxArtifactSummaryDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "LinuxArtifacts",
    )?;
    let catalog_scope = source.catalog_scope(case_conn, case_root)?;
    let generation = source.generation()?;
    let mut summary = get_linux_artifact_summary(&source, offset, limit)?;
    let artifacts = source.artifacts();
    for record in &mut summary.system_configs {
        let artifact = artifacts.find_by_id(&record.artifact_id)?.ok_or_else(|| {
            AnalysisServiceError::InvalidInput(format!(
                "system config artifact {} is missing from source snapshot",
                record.artifact_id
            ))
        })?;
        let source_object_id = artifact.source_object_id.ok_or_else(|| {
            AnalysisServiceError::InvalidInput(format!(
                "system config artifact {} is missing source object id",
                record.artifact_id
            ))
        })?;
        record.evidence_ref = Some(
            domain::evidence_lineage::EvidenceRef::file(generation.clone(), source_object_id)
                .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?,
        );
    }
    catalog_scope.validate_cached()?;
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
pub fn get_source_linux_system_config_page(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    config_kind: &str,
    offset: u64,
    limit: u32,
) -> Result<domain::analysis_query::LinuxSystemConfigPageDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "LinuxArtifacts",
    )?;
    get_linux_system_config_page(&source, config_kind, offset, limit)
}

/// Cap on how many historical extraction-failure audit entries are folded
/// into one module's warnings.
const PLUGIN_DIAGNOSTIC_AUDIT_LIMIT: u32 = 50;

/// List the plugin modules of one data source: every loaded plugin matching
/// the source platform, joined with its source-database artifact counts and
/// the extraction diagnostics recorded in the case audit trail.
pub fn get_source_plugin_modules(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<Vec<PluginModuleDto>, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        PLUGIN_CAPABILITY_KEY,
    )?;
    let metas = plugin_metas_for_platform(source.platform);
    if metas.is_empty() {
        return Ok(Vec::new());
    }
    let warnings = plugin_extraction_warnings(case_conn, &case_id.0);
    list_plugin_modules(&source, &metas, &warnings)
}

/// One page of generic artifact entries for one plugin family of one source.
#[allow(clippy::too_many_arguments)]
pub fn get_source_plugin_family_entries(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    plugin_id: &str,
    family: &str,
    offset: u64,
    limit: u32,
) -> Result<PluginFamilyEntriesDto, AnalysisServiceError> {
    let source = open_for_capability(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        PLUGIN_CAPABILITY_KEY,
    )?;
    let metas = plugin_metas_for_platform(source.platform);
    let plugin = metas
        .iter()
        .find(|meta| meta.plugin_id == plugin_id)
        .ok_or_else(|| {
            AnalysisServiceError::InvalidInput(format!(
                "plugin '{plugin_id}' is not loaded for this source platform"
            ))
        })?;
    get_plugin_family_entries(&source, plugin, family, offset, limit)
}

/// Metadata of the currently loaded plugins for one evidence platform. An
/// empty result means plugins are disabled, absent, or all refused — the
/// module group simply does not render.
fn plugin_metas_for_platform(platform: DataSourcePlatform) -> Vec<PluginModuleMeta> {
    let expected = match platform {
        DataSourcePlatform::Windows => "windows",
        DataSourcePlatform::Linux => "linux",
        DataSourcePlatform::Android => return Vec::new(),
        DataSourcePlatform::Unknown => return Vec::new(),
    };
    analysis_plugins::plugin_loader::load_all()
        .iter()
        .map(|plugin| plugin.module_meta())
        .filter(|meta| meta.evidence_platform == expected)
        .collect()
}

/// Recent plugin extraction failures from the case audit trail, grouped by
/// plugin id. Audit reads degrade to empty on any problem: module listings
/// must stay available even when the audit log is unreadable.
fn plugin_extraction_warnings(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> BTreeMap<String, Vec<String>> {
    let mut warnings: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let entries = AuditRepo::new(case_conn).query(
        Some(case_id),
        Some(AuditAction::PluginExtractFailed.as_str()),
        PLUGIN_DIAGNOSTIC_AUDIT_LIMIT,
        0,
    );
    let Ok(entries) = entries else {
        return warnings;
    };
    for entry in entries {
        let Some(plugin_id) = entry.resource_id else {
            continue;
        };
        warnings
            .entry(plugin_id)
            .or_default()
            .push(plugin_diagnostic_text(&entry.details));
    }
    warnings
}

/// Render one `plugin.extract_failed` audit details payload as a single
/// human-readable diagnostic line.
fn plugin_diagnostic_text(details: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(details) else {
        return details.to_string();
    };
    let path = value.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let error = value.get("error").and_then(|v| v.as_str()).unwrap_or("");
    if path.is_empty() {
        error.to_string()
    } else {
        format!("{path}: {error}")
    }
}
