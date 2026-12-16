//! Real-E01 acceptance for unified import and managed timeline work.
//! Set FORENSICS_E01_FIXTURE to an existing E01 filesystem image and run:
//!
//! ```text
//! $env:FORENSICS_E01_FIXTURE = "<path-to-real.e01>"
//! cargo test -p app-services --test capability_lifecycle_e2e -- --include-ignored --nocapture
//! ```
//!
//! Unified import publishes catalog, search, timeline and artifact results.
//! A managed timeline request preserves the published capability results.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use app_services::import as post_import_service;
use app_services::import::PostImportRuntime;
use app_services::import::StructureRunCapabilityPort;
use domain::capability::{
    CapabilityKind as CapabilityKindDto, CapabilityState as CapabilityStateDto,
};
use domain::DataSourcePlatform;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::DbError;
use source_kernel::task_runtime::TaskManager;

#[path = "support/unified_import_fixture.rs"]
mod unified_import;

fn matrix_state(
    sources: &[domain::capability::SourceCapability],
    source_id: &str,
    kind: CapabilityKindDto,
) -> CapabilityStateDto {
    sources
        .iter()
        .find(|row| row.data_source_id == source_id && row.capability == kind)
        .unwrap_or_else(|| panic!("missing {kind:?} row for {source_id}"))
        .state
}

#[test]
#[ignore = "requires a real E01 image; runs minutes; use --include-ignored"]
fn detached_import_lifecycle_capability_matrix() {
    let image = PathBuf::from(
        std::env::var_os("FORENSICS_E01_FIXTURE")
            .expect("FORENSICS_E01_FIXTURE must identify a real E01 image"),
    );
    assert!(image.is_file(), "configured E01 image must exist");
    let temp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(temp.path().join("cases")).unwrap();
    let active = app_services::cases::create_case(
        temp.path().join("cases").as_path(),
        "e2e-cap",
        Some("tester"),
    )
    .unwrap();

    let outcome =
        active
            .with_write::<_, persistence_sqlite::DbError>(|case_conn| {
                let config = import_core::pipeline::prepare_import_source_config_from_path(
                    &image.to_string_lossy(),
                    DataSourcePlatform::Windows,
                )
                .map_err(|error| DbError::System(error.to_string()))?;
                let job_id =
                    JobRepo::new(case_conn).create(&active.meta.id.0, "e2e detached import")?;
                let cancel = Arc::new(AtomicBool::new(false));
                let outcome = unified_import::execute(
                    case_conn,
                    &active.meta.id,
                    &active.case_root,
                    config,
                    &job_id,
                    unified_import::ImportSettings {
                        max_import_workers: Some(1),
                        max_analysis_workers: Some(1),
                        analysis_mode: ImportAnalysisMode::MetadataOnly,
                        cancel: &cancel,
                        capabilities: &StructureRunCapabilityPort::ordinary(),
                    },
                )?;

                let source_id: String =
                    persistence_sqlite::repositories::DataSourceRepo::new(case_conn)
                        .find_by_case(&active.meta.id)?
                        .into_iter()
                        .next()
                        .expect("imported source")
                        .id
                        .0;

                let before = app_services::cases::derive_capability_matrix(
                    case_conn,
                    &active.case_root,
                    &active.meta.id,
                )
                .map_err(|error| DbError::System(error.to_string()))?;
                assert_eq!(
                    matrix_state(&before.sources, &source_id, CapabilityKindDto::Catalog),
                    CapabilityStateDto::Ready,
                    "catalog must be ready after detached import"
                );
                assert_eq!(
                    matrix_state(&before.sources, &source_id, CapabilityKindDto::Search),
                    CapabilityStateDto::Ready,
                    "search mirrors catalog and must be ready"
                );
                assert_eq!(
                    matrix_state(&before.sources, &source_id, CapabilityKindDto::Timeline),
                    CapabilityStateDto::Ready,
                    "timeline must be ready after unified import"
                );
                assert_eq!(
                    matrix_state(&before.sources, &source_id, CapabilityKindDto::Artifacts),
                    CapabilityStateDto::Ready,
                    "artifact extraction must be ready after unified import"
                );

                let runtime = PostImportRuntime {
                    tasks: Arc::new(TaskManager::new()),
                    capabilities: Arc::new(
                        app_services::import::StructureRunCapabilityPort::ordinary(),
                    ),
                    events: None,
                };
                post_import_service::rebuild_timeline(
                    &runtime,
                    &active.meta.id,
                    &active.case_root,
                    Some(&source_id),
                )
                .map_err(|error| DbError::System(error.to_string()))?;

                let after = app_services::cases::derive_capability_matrix(
                    case_conn,
                    &active.case_root,
                    &active.meta.id,
                )
                .map_err(|error| DbError::System(error.to_string()))?;
                assert_eq!(
                    matrix_state(&after.sources, &source_id, CapabilityKindDto::Timeline),
                    CapabilityStateDto::Ready,
                    "timeline must be ready after projection rebuild"
                );
                assert_eq!(
                    matrix_state(&after.sources, &source_id, CapabilityKindDto::Graph),
                    CapabilityStateDto::Ready,
                    "graph mirrors timeline and must be ready"
                );
                assert_eq!(
                    matrix_state(&after.sources, &source_id, CapabilityKindDto::Artifacts),
                    CapabilityStateDto::Ready,
                );
                Ok(outcome)
            })
            .expect("detached import completes");

    assert_eq!(outcome.status, "completed");
    assert!(outcome.finished_at.is_some());
    eprintln!("unified import completed: {}", outcome.detail);
}
