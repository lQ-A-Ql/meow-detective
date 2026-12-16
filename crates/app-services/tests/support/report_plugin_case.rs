use std::sync::{atomic::AtomicBool, Arc};

use domain::DataSourcePlatform;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use source_kernel::source_db::ActiveCase;

use crate::tests::unified_import_fixture as unified_import;

pub fn imported_case() -> (tempfile::TempDir, ActiveCase) {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/report-plugin-fixtures");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let evidence = root.path().join("evidence");
    let registry = evidence.join("Windows/System32/config");
    std::fs::create_dir_all(&registry).unwrap();
    std::fs::write(
        registry.join("SOFTWARE"),
        testing::builders::synthetic_software_hive(),
    )
    .unwrap();
    std::fs::write(evidence.join("report.mfx"), b"plugin report input").unwrap();
    let active =
        crate::case_service::create_case(&root.path().join("cases"), "plugin-report", None)
            .unwrap();
    let mut connection = active.write_session().unwrap();
    let job = JobRepo::new(&*connection)
        .create(&active.meta.id.0, "Plugin report catalog")
        .unwrap();
    let config = import_precheck::prepare_import_source_config_from_path(
        evidence.to_str().unwrap(),
        DataSourcePlatform::Windows,
    )
    .unwrap();
    let capabilities = crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
        .with_plugins(analysis_plugins::plugin_loader::PluginLoadReport::default());
    unified_import::execute(
        &mut connection,
        &active.meta.id,
        &active.case_root,
        config,
        &job,
        unified_import::ImportSettings {
            cancel: &Arc::new(AtomicBool::new(false)),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            capabilities: &capabilities,
        },
    )
    .unwrap();
    drop(connection);
    (root, active)
}
