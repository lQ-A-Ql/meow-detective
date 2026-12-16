//! Verifies that Linux artifact extraction is automatic after source import.

use app_services::{case_service, structure_run_capabilities};
use import_core::{
    import_analysis::ImportAnalysisMode, import_precheck::prepare_import_source_config_from_path,
};
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use persistence_sqlite::repositories::job_repo::JobRepo;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use structure_run_capabilities::StructureRunCapabilityPort;

#[path = "support/managed_capabilities.rs"]
mod managed_capabilities;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

#[test]
fn linux_logical_import_auto_extracts_identity_and_service_artifacts() {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/linux-auto-import");
    std::fs::create_dir_all(&workspace).unwrap();
    let tmp = tempfile::tempdir_in(workspace).unwrap();
    let evidence = tmp.path().join("linux-root");
    std::fs::create_dir_all(evidence.join("etc/systemd/system")).unwrap();
    std::fs::create_dir_all(evidence.join("var/lib/docker/containers/abc")).unwrap();
    std::fs::write(evidence.join("etc/hostname"), "auto-linux\n").unwrap();
    std::fs::write(
        evidence.join("etc/os-release"),
        "PRETTY_NAME=\"Test Linux\"\nVERSION_ID=\"9\"\n",
    )
    .unwrap();
    std::fs::write(evidence.join("etc/hosts"), "192.0.2.10 auto-linux\n").unwrap();
    std::fs::write(
        evidence.join("etc/systemd/system/forensic.service"),
        "[Service]\nExecStart=/usr/bin/forensic\n",
    )
    .unwrap();
    std::fs::write(
        evidence.join("var/lib/docker/containers/abc/config.v2.json"),
        r#"{"Name":"/forensic-worker","Config":{"Image":"registry.example/worker:v1"}}"#,
    )
    .unwrap();

    let active =
        case_service::create_case(tmp.path(), "linux-auto-artifacts", Some("test")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let job_id =
                JobRepo::new(conn).create(&active.meta.id.0, "Linux automatic artifact import")?;
            let config = prepare_import_source_config_from_path(
                &evidence.to_string_lossy(),
                domain::DataSourcePlatform::Linux,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let outcome = unified_import::execute_terminal(
                conn,
                &active.meta.id,
                &active.case_root,
                config,
                &job_id,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &StructureRunCapabilityPort::ordinary(),
                },
            )?;
            assert_eq!(outcome.state, domain::structure::RunState::Partial);
            assert_eq!(outcome.job.status, "completed");
            assert!(outcome.job.partial);
            managed_capabilities::assert_states(
                &active,
                domain::capability::CapabilityState::Partial,
            );
            let source_id =
                persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&*conn)
                    .find_by_case(&active.meta.id)?
                    .first()
                    .expect("imported source")
                    .id
                    .clone();
            let source_conn = persistence_source::SourceReadSession::open_registered(
                &*conn,
                &active.case_root,
                &source_id,
            )?;
            let artifacts = ArtifactRepo::new(&source_conn).count()?;
            assert!(
                artifacts >= 3,
                "automatic Linux extraction should persist identity/config artifacts"
            );
            Ok(())
        })
        .unwrap();
}
