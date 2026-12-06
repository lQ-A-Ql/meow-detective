use domain::DataSourceKind;
use import_core::import_precheck::ImportSourceConfig;
use source_reconstruction::cluster_service::LinuxEvidenceSetImportPlan;

use super::{ImportError, ImportRequest, ImportSourceKind};

pub(super) struct ImportPlan {
    pub sources: Vec<ImportSourceConfig>,
    pub evidence_set: Option<LinuxEvidenceSetImportPlan>,
}

pub(super) fn plan(request: &ImportRequest) -> Result<ImportPlan, ImportError> {
    if request.source_kind == ImportSourceKind::LinuxEvidenceSet {
        let plan = source_reconstruction::cluster_service::plan_linux_evidence_set_import(
            &request.source_path,
            request.profile.clone(),
        )?;
        return Ok(ImportPlan {
            sources: plan.member_import_configs()?,
            evidence_set: Some(plan),
        });
    }
    let kind =
        (request.source_kind == ImportSourceKind::LocalDisk).then_some(DataSourceKind::LocalDisk);
    let source = import_core::import_precheck::prepare_import_source_config_with_kind(
        &request.source_path,
        request.platform,
        request.profile.clone(),
        kind,
    )?;
    Ok(ImportPlan {
        sources: vec![source],
        evidence_set: None,
    })
}
