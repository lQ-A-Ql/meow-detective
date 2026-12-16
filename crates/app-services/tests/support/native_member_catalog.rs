use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::{structure::AcquisitionId, CaseId, DataSource, JobId};
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogBuildResult;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::ImportSourceConfig;
use persistence_sqlite::repositories::LinuxImportSetRepo;

pub fn build(
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    case: &CaseId,
    config: ImportSourceConfig,
    job: &JobId,
    cancel: &Arc<AtomicBool>,
) -> (DataSource, CatalogBuildResult) {
    let source = evidence_access::datasource_service::attach_data_source_with_storage(
        connection,
        case,
        &config.source_name,
        &config.source_path,
        config.kind.clone(),
        config.platform,
        config.profile.clone(),
    )
    .unwrap();
    let member = config.import_set.as_ref().unwrap().clone();
    LinuxImportSetRepo::new(&*connection)
        .bind_member_source(
            &case.0,
            &domain::structure::StructureImportSetMember {
                id: member.import_set_id.clone(),
                index: member.member_index,
                count: member.member_count,
            },
            &source.id.0,
        )
        .unwrap();
    let result = build_native_catalog(NativeCatalogRequest {
        connection,
        case_id: case,
        case_root: root,
        source: &source,
        job_id: job,
        import_config: config,
        input_policy: CatalogInputPolicy::Observe(AcquisitionId(member.import_set_id.clone())),
        cancel,
        deadline_unix_ms: None,
        max_workers: Some(1),
        event_sink: None,
        profiler: None,
        validate_publication: None,
    })
    .unwrap();
    LinuxImportSetRepo::new(&*connection)
        .update_member_state(&member.import_set_id, member.member_index, "ready", None)
        .unwrap();
    (source, result)
}
