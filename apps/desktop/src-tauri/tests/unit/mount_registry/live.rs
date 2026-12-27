use super::{wait_until_released, MountRegistry};
use app_services::evidence::MountService;
use domain::{DataSourceKind, DataSourcePlatform};
use evidence_mount::MountReadPolicy;
use persistence_sqlite::{
    repositories::{DataSourceRepo, JobRepo, SourceRevisionRepo},
    CaseReadSession,
};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

#[test]
#[ignore = "requires the Windows Dokan runtime and an available drive letter"]
fn imported_raw_mount_reads_ranges_rejects_writes_and_releases_retired_source() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/backend-mount-live-validation");
    std::fs::create_dir_all(&directory).unwrap();
    let workspace = tempfile::tempdir_in(directory).unwrap();
    let image = testing::builders::minimal_ext4_image();
    let path = workspace.path().join("evidence.raw");
    std::fs::write(&path, &image).unwrap();
    let active = app_services::cases::create_case(workspace.path(), "Live mount", None).unwrap();
    let source = {
        let mut db = active.write_session().unwrap();
        let config = import_core::pipeline::prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::Raw),
        )
        .unwrap();
        let job = JobRepo::new(&*db)
            .create(&active.meta.id.0, "Live mount import")
            .unwrap();
        crate::tests::unified_import::execute(
            &mut db,
            &active.meta.id,
            &active.case_root,
            config,
            &job,
            crate::tests::unified_import::ImportSettings {
                cancel: &Arc::new(AtomicBool::new(false)),
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
                capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
            },
        )
        .unwrap();
        DataSourceRepo::new(&*db)
            .find_by_case(&active.meta.id)
            .unwrap()
            .remove(0)
    };
    let mut db = CaseReadSession::open(&active.db_path()).unwrap();
    let session = MountService::new(&mut db, &active.case_root, &active.meta.id)
        .logical(&source.id, 1, MountReadPolicy::default())
        .unwrap();
    drop(db);
    let registry = MountRegistry::default();
    let mounted = registry
        .mount_session(session.clone(), None, &active.meta.id.0)
        .unwrap();
    let mounted_file = format!("{}\\test.txt", mounted.target.mount_point);
    {
        let mut file = std::fs::File::open(&mounted_file).unwrap();
        file.seek(SeekFrom::Start(6)).unwrap();
        let mut bytes = [0u8; 5];
        file.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"World");
    }
    assert!(std::fs::OpenOptions::new()
        .write(true)
        .open(&mounted_file)
        .is_err());
    assert_eq!(
        registry
            .status(&mounted.target.mount_id)
            .unwrap()
            .active_handle_count,
        0
    );
    registry.unmount(&mounted.target.mount_id).unwrap();
    wait_until_released(&mounted.target.mount_point);

    let mounted = registry
        .mount_session(session, None, &active.meta.id.0)
        .unwrap();
    let mounted_file = format!("{}\\test.txt", mounted.target.mount_point);
    {
        let db = active.write_session().unwrap();
        let revisions = SourceRevisionRepo::new(&*db);
        let (_, mut content) = revisions.current(&active.meta.id.0, &source.id.0).unwrap();
        content.acquisition_id =
            domain::structure::AcquisitionId::new("retired-live-mount").unwrap();
        revisions
            .bind(&active.meta.id.0, &source.id.0, &content, true)
            .unwrap();
    }
    assert!(std::fs::read(&mounted_file).is_err());
    registry
        .cleanup_source(&active.meta.id.0, &source.id.0)
        .unwrap();
    wait_until_released(&mounted.target.mount_point);
    assert!(registry.list().unwrap().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), image);
    persistence_source::runtime::close_case_source_stores(&active.case_root).unwrap();
}
