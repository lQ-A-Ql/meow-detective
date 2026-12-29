use app_services::cases as case_service;
use domain::DataSourcePlatform;
use emulation_services::emulation_plan as mount_service;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_source::instrumentation::ProcessMeasurement;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use std::sync::{atomic::AtomicBool, Arc};

#[path = "support/unified_import_fixture.rs"]
mod unified_import_fixture;

#[test]
fn fresh_ext4_image_cache_rejects_changed_or_missing_sources() {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/emulation-preflight-cache");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let image = root.path().join("image.raw");
    let archive = cpio::newc::Builder::new("kernel/drivers/ata/ata_piix.ko")
        .mode(0o100644)
        .write(Vec::new(), 0)
        .finish()
        .unwrap();
    let initramfs = cpio::newc::trailer(archive).unwrap();
    let bytes = testing::builders::linux_root_ext4_image_with_initramfs(&initramfs);
    std::fs::write(&image, &bytes).unwrap();
    let active = case_service::create_case(root.path(), "preflight-cache", None).unwrap();
    let mut conn = active.write_session().unwrap();
    let job = JobRepo::new(&*conn)
        .create(&active.meta.id.0, "Ext4 import")
        .unwrap();
    let config = import_precheck::prepare_import_source_config_from_path(
        image.to_str().unwrap(),
        DataSourcePlatform::Linux,
    )
    .unwrap();
    unified_import_fixture::execute(
        &mut conn,
        &active.meta.id,
        &active.case_root,
        config,
        &job,
        unified_import_fixture::ImportSettings {
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
        },
    )
    .unwrap();
    let source = DataSourceRepo::new(&*conn)
        .find_by_case(&active.meta.id)
        .unwrap()
        .remove(0)
        .id;
    drop(conn);
    let mut reader = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
    let first =
        mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
            .preflight(&source)
            .unwrap()
            .preflight;
    let work = ProcessMeasurement::start().unwrap();
    let second =
        mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
            .preflight(&source)
            .unwrap()
            .preflight;
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(second).unwrap()
    );
    assert_eq!(work.snapshot().scan_calls, 0);
    drop(work);
    mount_service::clear_emulation_preflight_cache();
    let work = ProcessMeasurement::start().unwrap();
    mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
        .preflight(&source)
        .unwrap();
    assert!(
        work.snapshot().scan_calls > 0,
        "retirement invalidation requires a new inspection"
    );
    drop(work);
    std::fs::File::options()
        .write(true)
        .open(&image)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1))
        .unwrap();
    assert!(
        mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
            .preflight(&source)
            .is_err()
    );
    std::fs::OpenOptions::new()
        .write(true)
        .open(&image)
        .unwrap()
        .set_len(bytes.len() as u64 + 512)
        .unwrap();
    assert!(
        mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
            .preflight(&source)
            .is_err()
    );
    std::fs::remove_file(&image).unwrap();
    assert!(
        mount_service::EmulationService::new(&mut reader, &active.case_root, &active.meta.id)
            .preflight(&source)
            .is_err()
    );
}
