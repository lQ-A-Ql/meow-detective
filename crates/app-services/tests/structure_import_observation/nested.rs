use app_services::nested_evidence_service::register_fixed_vhd_range;
use domain::DataSourceId;
use import_core::native_catalog_service::{
    build_native_catalog, CatalogInputPolicy, NativeCatalogRequest,
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::*;

fn nested(fixture: &Fixture) -> ImportSourceConfig {
    let path = fixture.root.path().join("nested-parent");
    std::fs::create_dir(&path).unwrap();
    let mut bytes = testing::builders::ext4::minimal_ext4_image();
    let size = bytes.len() as u64;
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&size.to_be_bytes());
    footer[48..56].copy_from_slice(&size.to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|byte| u32::from(*byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    bytes.extend_from_slice(&footer);
    std::fs::write(path.join("child.vhd"), bytes).unwrap();
    let source = evidence_access::datasource_service::attach_data_source_with_storage(
        &fixture.connection,
        &fixture.case_id,
        "Native nested parent",
        &path,
        DataSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
        None,
    )
    .unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Parent native catalog")
        .unwrap();
    build_native_catalog(NativeCatalogRequest {
        connection: &fixture.connection,
        case_id: &fixture.case_id,
        case_root: fixture.root.path(),
        source: &source,
        job_id: &job,
        import_config: config(&path, DataSourceKind::LogicalDirectory),
        input_policy: CatalogInputPolicy::Observe(domain::structure::AcquisitionId(
            source.id.0.clone(),
        )),
        cancel: &Arc::new(AtomicBool::new(false)),
        max_workers: Some(1),
        event_sink: None,
        profiler: None,
        validate_publication: None,
    })
    .unwrap();
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &source.id,
    )
    .unwrap();
    let entry = FileRepo::new(&control)
        .find_by_path_prefix(&source.id, "")
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "child.vhd")
        .unwrap();
    let global = evidence_access::source_db::encode_source_scoped_id(&source.id, &entry.id.0);
    let identity = evidence_access::digest_service::identity::snapshot(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &evidence_access::digest_service::DigestTarget {
            data_source_id: Some(&source.id.0),
            file_id: Some(&global),
            partition_index: None,
        },
    )
    .unwrap();
    let registered = register_fixed_vhd_range(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &source.id.0,
        &entry.id.0,
        &identity.revision,
        &AtomicBool::new(false),
    )
    .unwrap();
    let id = DataSourceId(registered.result.derived_data_source_id);
    let child = DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == id)
        .unwrap();
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &id.0)
        .is_err());
    ImportSourceConfig::for_nested_range(&child, DataSourcePlatform::Linux)
}

#[test]
fn registered_nested_range_without_a_revision_imports_through_its_first_authorized_observation() {
    let fixture = Fixture::new();
    let config = nested(&fixture);
    assert!(config.profile.is_none());
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import native nested range")
        .unwrap();
    let run = submit(&fixture, config.clone(), &job);
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    assert!(matches!(
        &submission.inputs[0],
        StructureInputRef::Intake { .. }
    ));
    let options = &submission.import_options.as_ref().unwrap().sources[0];
    assert_eq!(options.profile.as_deref(), Some("nested_range"));
    assert_eq!(options.platform, DataSourcePlatform::Linux);
    let state = execute(&fixture, &run);
    assert_eq!(
        state,
        RunState::Succeeded,
        "persisted bootstrap result: {:?}",
        result(&fixture, &run)
    );
    assert!(matches!(
        result(&fixture, &run),
        StructureBootstrapResult::Observed { .. }
    ));
    let repeated = submit(&fixture, config, &job);
    assert!(!repeated.created);
    assert_eq!(repeated.run.registration.owner, run.run.registration.owner);
}
