use analysis_core::analysis_service;
use app_services::{case_service, structure_run_capabilities::StructureRunCapabilityPort};
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};
use source_reconstruction::cluster_service;
use std::sync::{atomic::AtomicBool, Arc};

#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

#[test]
fn raw_ext4_import_catalog_and_artifact_identity_agree_on_primary_file_and_symlink() {
    let inputs = [
        (
            testing::builders::ext4::linux_root_ext4_image_os_release_files(
                b"ID=primary\nPRETTY_NAME='Primary Linux'\nVERSION_ID=1\n",
                b"ID=vendor\nPRETTY_NAME='Vendor Linux'\nVERSION_ID=2\n",
            ),
            "Primary Linux",
            "primary",
        ),
        (
            testing::builders::ext4::linux_root_ext4_image_os_release_symlink(
                b"../usr/lib/os-release",
            ),
            "CentOS Linux 7 (Core)",
            "centos",
        ),
    ];
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/linux-identity-pipeline");
    std::fs::create_dir_all(&output).unwrap();
    for (bytes, expected_name, expected_id) in inputs {
        let workspace = tempfile::tempdir_in(&output).unwrap();
        let evidence = workspace.path().join("identity.raw");
        std::fs::write(&evidence, &bytes).unwrap();
        let active = case_service::create_case(workspace.path(), "identity", None).unwrap();
        let config = import_core::import_precheck::prepare_import_source_config_from_path(
            evidence.to_str().unwrap(),
            domain::DataSourcePlatform::Linux,
        )
        .unwrap();
        active
            .with_write(|connection| -> persistence_sqlite::DbResult<_> {
                let catalog_job =
                    JobRepo::new(connection).create(&active.meta.id.0, "OS identity catalog")?;
                let cancel = Arc::new(AtomicBool::new(false));
                unified_import::execute(
                    connection,
                    &active.meta.id,
                    &active.case_root,
                    config,
                    &catalog_job,
                    unified_import::ImportSettings {
                        cancel: &cancel,
                        max_import_workers: Some(1),
                        max_analysis_workers: Some(1),
                        analysis_mode: ImportAnalysisMode::MetadataOnly,
                        capabilities: &StructureRunCapabilityPort::ordinary(),
                    },
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!(
                        "execute metadata-only import: {error}"
                    ))
                })?;
                let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
                assert_eq!(sources.len(), 1);
                let source_id = &sources[0].id;
                let initial_control = persistence_source::SourceReadSession::open_registered(
                    connection,
                    &active.case_root,
                    source_id,
                )?;
                let initial_generation =
                    persistence_source::control::generation::generation_name(&initial_control)?;
                assert!(
                    active
                        .case_root
                        .join("sources")
                        .join(&source_id.0)
                        .join(&initial_generation)
                        .join("source-generation.manifest.json")
                        .is_file(),
                    "initial generation manifest is missing: {initial_generation}"
                );
                drop(initial_control);
                let facts = cluster_service::collect_linux_evidence_facts(
                    connection,
                    &active.case_root,
                    &active.meta.id,
                    source_id,
                );
                assert_eq!(
                    facts.operating_system.as_deref(),
                    Some(expected_name),
                    "{:?}",
                    facts.diagnostics
                );
                let mut prepared = bound_analysis::PreparedAnalysis::new(
                    connection,
                    &active.case_root,
                    &active.meta.id,
                    source_id,
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!(
                        "prepare initial analysis: {error}"
                    ))
                })?;
                let baseline = prepared.baseline().unwrap();
                let run = analysis_service::run_bound_analysis(
                    &mut prepared.input().unwrap(),
                    analysis_service::AnalysisRequest {
                        baseline: &baseline,
                        categories: &["LinuxSystemConfig"],
                        runtime: &analysis_service::AnalysisSourceReadRuntime::default(),
                        cancel: cancel.clone(),
                        run_id: "linux-identity",
                        browser_password: None,
                    },
                    |_| {},
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!("run initial analysis: {error}"))
                })?;
                assert!(run.dto.artifact_count > 0);
                let published = confirmed_analysis::artifacts(
                    connection,
                    &active.case_root,
                    &active.meta.id,
                    source_id,
                    &cancel,
                );
                let receipt = analysis_service::current_artifacts_receipt(
                    connection,
                    &active.meta.id,
                    source_id,
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!(
                        "read current artifacts receipt: {error}"
                    ))
                })?;
                let summary = analysis_service::get_source_linux_summary(
                    connection,
                    &active.case_root,
                    &active.meta.id,
                    source_id,
                    &receipt,
                    0,
                    200,
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!(
                        "read pinned Linux summary: {error}"
                    ))
                })?;
                assert!(!summary.system_configs.is_empty());
                let control = persistence_source::SourceReadSession::open_registered(
                    connection,
                    &active.case_root,
                    source_id,
                )?;
                let catalog = persistence_source::repositories::file_repo::FileRepo::new(&control);
                for record in &summary.system_configs {
                    let reference = record
                        .evidence_ref
                        .as_ref()
                        .expect("confirmed Linux config has a file evidence reference");
                    assert_eq!(
                        reference.kind(),
                        domain::evidence_lineage::EvidenceKind::File
                    );
                    assert_eq!(
                        reference.source(),
                        Some(receipt.generation().source_revision())
                    );
                    let local_id = domain::FileEntryId(
                        reference
                            .local_id()
                            .expect("file reference has a local id")
                            .to_owned(),
                    );
                    let file = catalog
                        .find_by_id(&local_id)?
                        .expect("Linux config reference resolves in the bound source catalog");
                    assert_eq!(file.data_source_id, *source_id);
                }
                let identity = summary.system_info.unwrap();
                assert_eq!(identity.os_pretty_name.as_deref(), Some(expected_name));
                assert_eq!(identity.os_id.as_deref(), Some(expected_id));
                assert!(published.is_complete());
                let current_generation =
                    persistence_source::control::generation::generation_name(&control)?;
                let mut prepared = bound_analysis::PreparedAnalysis::new(
                    connection,
                    &active.case_root,
                    &active.meta.id,
                    source_id,
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!("prepare replay analysis: {error}"))
                })?;
                let baseline = prepared.baseline().unwrap();
                assert!(baseline.reference().is_some());
                assert_ne!(
                    baseline.reference().unwrap().generation_name,
                    current_generation,
                    "fixture must exercise checkpoint reuse after a later publication"
                );
                let replay = analysis_service::run_bound_analysis(
                    &mut prepared.input().unwrap(),
                    analysis_service::AnalysisRequest {
                        baseline: &baseline,
                        categories: &["LinuxSystemConfig"],
                        runtime: &analysis_service::AnalysisSourceReadRuntime::default(),
                        cancel: cancel.clone(),
                        run_id: "linux-identity-replay",
                        browser_password: None,
                    },
                    |_| {},
                )
                .map_err(|error| {
                    persistence_sqlite::DbError::System(format!(
                        "run Linux identity replay analysis: {error}"
                    ))
                })?;
                assert!(
                    replay.dto.checkpoint_hit_count > 0,
                    "checkpoint hits: {}, warnings: {:?}, diagnostics: {:?}",
                    replay.dto.checkpoint_hit_count,
                    replay.dto.warnings,
                    replay.dto.diagnostic_counts
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(std::fs::read(&evidence).unwrap(), bytes);
    }
}
