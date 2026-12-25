use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use domain::DataSourceKind;
use evidence_access::storage_pools::open_mdraid_reader;
use evidence_access::storage_pools::write_mdraid_descriptor;
use evidence_access::storage_pools::PreparedMdRaidFilesystem;

#[test]
fn mdraid_open_errors_preserve_cancellation_and_other_io_kinds() {
    use domain::error::ServiceErrorCategory;
    use evidence_access::storage_pools::MdRaidPlanError;

    let cancelled = MdRaidPlanError::from(std::io::Error::new(
        std::io::ErrorKind::Interrupted,
        "operation cancelled",
    ));
    assert!(matches!(
        cancelled.category(),
        domain::error::ErrorCategory::Cancelled
    ));
    assert!(matches!(cancelled, MdRaidPlanError::Cancelled));
    let unavailable = MdRaidPlanError::from(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "source unavailable",
    ));
    assert!(matches!(
        unavailable.category(),
        domain::error::ErrorCategory::Io
    ));
    assert!(matches!(
        unavailable,
        MdRaidPlanError::Io(error) if error.kind() == std::io::ErrorKind::NotFound,
    ));
}

#[test]
fn native_md_ext4_uses_shared_filesystem_discovery_and_bounded_reads() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/mdraid");
    let workspace = tempfile::tempdir().unwrap();
    let paths = (0..2)
        .map(|index| {
            let path = workspace.path().join(format!("member-{index}.raw"));
            let compressed = File::open(
                root.join("raid0-ext4")
                    .join(format!("member-{index}.raw.gz")),
            )
            .unwrap();
            std::io::copy(
                &mut flate2::read::GzDecoder::new(compressed),
                &mut File::create(&path).unwrap(),
            )
            .unwrap();
            path
        })
        .collect::<Vec<_>>();
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let plans = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(plans.len(), 1);
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        open_mdraid_reader(&plans[0], &AtomicBool::new(true)),
        Err(evidence_access::storage_pools::MdRaidPlanError::Cancelled),
    ));
    let collection = evidence_access::datasource_service::ImageCollectionPlan::prepare(
        &paths
            .iter()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
            })
            .collect::<Vec<_>>(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        plans,
        evidence_access::storage_pools::discover_mdraid_from_collection(
            &collection,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .unwrap()
    );
    let mut changed_plan = plans[0].clone();
    changed_plan.layout += 1;
    assert!(open_mdraid_reader(&changed_plan, &cancel).is_err());
    let mut duplicate_slot = plans[0].clone();
    duplicate_slot.members[1].superblock.dev_number =
        duplicate_slot.members[0].superblock.dev_number;
    duplicate_slot.members[1].superblock.dev_roles =
        duplicate_slot.members[0].superblock.dev_roles.clone();
    assert!(open_mdraid_reader(&duplicate_slot, &cancel).is_err());
    let descriptor = write_mdraid_descriptor(workspace.path(), &plans[0]).unwrap();
    let logical_size = open_mdraid_reader(&plans[0], &cancel)
        .unwrap()
        .logical_size();
    let factory = evidence_access::source_runtime::open_factory_with_cancel(
        &descriptor,
        &DataSourceKind::MdRaid,
        &cancel,
    )
    .unwrap();
    cancel.store(true, Ordering::Release);
    assert_eq!(
        factory
            .open_reader_with_cancel(&cancel)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::Interrupted,
    );
    assert_eq!(
        evidence_access::source_runtime::open_factory_with_cancel(
            &descriptor,
            &DataSourceKind::MdRaid,
            &cancel,
        )
        .err()
        .unwrap()
        .kind(),
        std::io::ErrorKind::Interrupted,
    );
    cancel.store(false, Ordering::Release);
    assert_eq!(
        factory
            .open_reader_with_cancel(&cancel)
            .unwrap()
            .info()
            .size,
        logical_size,
    );
    drop(factory);
    let mut tampered = plans[0].clone();
    let evidence_access::source_runtime::CollectionInput::PhysicalManifest(content) =
        &mut tampered.source_content[0]
    else {
        panic!("the public MD fixture uses physical members");
    };
    content.source_path.clear();
    std::fs::write(&descriptor, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert!(matches!(
        evidence_access::storage_pools::read_mdraid_descriptor(&descriptor),
        Err(evidence_access::storage_pools::MdRaidPlanError::Json(error)) if error.is_data(),
    ));
    std::fs::write(&descriptor, serde_json::to_vec_pretty(&plans[0]).unwrap()).unwrap();
    let prepared = PreparedMdRaidFilesystem::open(&descriptor, &AtomicBool::new(false)).unwrap();
    let probe = prepared.probe();
    assert_eq!(probe.candidates.len(), 1);
    assert_eq!(
        probe.candidates[0].kind,
        evidence_access::datasource_service::ImageFilesystemKind::Ext4
    );
    let filesystem = prepared.filesystem(&probe.candidates[0]).unwrap();
    let candidate = probe.candidates[0].clone();
    drop(prepared);
    let expected = std::fs::read(root.join("oracle.bin")).unwrap();
    assert_eq!(
        filesystem
            .read_file_range("evidence.bin", 4093, 8177)
            .unwrap(),
        expected[4093..4093 + 8177]
    );
    let mut file = evidence_access::file_service::open_filesystem_range_file(
        filesystem,
        "evidence.bin".to_string(),
        expected.len() as u64,
    )
    .unwrap();
    file.seek(SeekFrom::Start(7331)).unwrap();
    let mut actual = [0; 73];
    file.read_exact(&mut actual).unwrap();
    assert_eq!(actual, expected[7331..7331 + 73]);
    drop(file);
    let original_modified = std::fs::metadata(&paths[0]).unwrap().modified().unwrap();
    let original = std::fs::read(&paths[0]).unwrap();
    let payload_offset = original
        .windows(64)
        .position(|bytes| bytes == &expected[..64])
        .expect("native file payload");
    let mut changed = std::fs::OpenOptions::new()
        .write(true)
        .open(&paths[0])
        .unwrap();
    changed
        .seek(SeekFrom::Start(payload_offset as u64))
        .unwrap();
    changed.write_all(&[expected[0] ^ 0x80]).unwrap();
    changed.sync_all().unwrap();
    changed
        .set_times(
            std::fs::FileTimes::new()
                .set_modified(original_modified + std::time::Duration::from_secs(2)),
        )
        .unwrap();
    drop(changed);
    assert!(plans[0].source_snapshot.validate().is_err());
    assert!(matches!(
        evidence_access::storage_pools::open_mdraid_reader(
            &plans[0],
            &std::sync::atomic::AtomicBool::new(false),
        ),
        Err(evidence_access::storage_pools::MdRaidPlanError::Io(_)),
    ));
    let result = PreparedMdRaidFilesystem::open(&descriptor, &AtomicBool::new(false))
        .map_err(|error| evidence_access::file_service::FileServiceError::other(error.to_string()))
        .and_then(|prepared| prepared.filesystem(&candidate))
        .and_then(|filesystem| {
            filesystem
                .read_file_range("evidence.bin", 0, 64)
                .map_err(evidence_access::file_service::FileServiceError::Io)
        });
    assert!(result.is_err());
}

#[test]
fn native_lvm_members_include_a_pv_without_metadata_and_preserve_file_bytes() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small");
    let fixture = root.join("lvm-native/mdraid-ext4");
    let workspace = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for index in 0..2 {
        let path = workspace.path().join(format!("pv-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixture.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        paths.push(path);
    }
    let mut metadata_free =
        evidence_access::datasource_service::open_evidence_reader(&paths[1], &DataSourceKind::Raw)
            .unwrap();
    let label = fs_lvm::parse_pv_label(&mut metadata_free, 0).unwrap();
    assert!(label.metadata_areas.is_empty());
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let plans = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(plans.len(), 1);
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        open_mdraid_reader(&plans[0], &AtomicBool::new(true)),
        Err(evidence_access::storage_pools::MdRaidPlanError::Cancelled),
    ));
    let collection = evidence_access::datasource_service::ImageCollectionPlan::prepare(
        &paths
            .iter()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
            })
            .collect::<Vec<_>>(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        plans,
        evidence_access::storage_pools::discover_mdraid_from_collection(
            &collection,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .unwrap()
    );
    assert_eq!(plans[0].members.len(), 2);
    for path in &paths {
        let facts = collection.native_observations(path, &kind).unwrap();
        assert!(facts.iter().any(|fact| matches!(
            fact.version,
            domain::structure::NativeVersion::Md {
                metadata_version: domain::structure::MdMetadataVersion::V1_2,
                ..
            }
        ) && fact.native_checksum_verified));
        assert!(facts
            .iter()
            .filter(|fact| matches!(fact.version, domain::structure::NativeVersion::Md { .. }))
            .all(|fact| matches!(
                fact.location,
                domain::structure::ObservationLocation::Unavailable { .. }
            )));
    }
    assert!(plans[0].members.iter().all(|member| matches!(
        &member.origin,
        evidence_access::storage_pools::MdRaidMemberOrigin::Lvm { identity, .. }
            if identity.pv_sources.len() == 2
                && identity.pv_sources[0].source_path != identity.pv_sources[1].source_path
    )));
    assert_eq!(
        open_mdraid_reader(&plans[0], &cancel)
            .unwrap()
            .logical_size(),
        14 * 1024 * 1024
    );
    let descriptor = write_mdraid_descriptor(workspace.path(), &plans[0]).unwrap();
    let prepared = PreparedMdRaidFilesystem::open(&descriptor, &AtomicBool::new(false)).unwrap();
    let probe = prepared.probe();
    assert_eq!(probe.candidates.len(), 1);
    let filesystem = prepared.filesystem(&probe.candidates[0]).unwrap();
    drop(prepared);
    let expected = std::fs::read(root.join("mdraid/oracle.bin")).unwrap();
    assert_eq!(
        filesystem
            .read_file_range("evidence.bin", 0, expected.len())
            .unwrap(),
        expected
    );
    drop(filesystem);
    let modified = paths[0].metadata().unwrap().modified().unwrap();
    let mut changed = File::options()
        .read(true)
        .write(true)
        .open(&paths[0])
        .unwrap();
    changed.seek(SeekFrom::Start(512)).unwrap();
    let mut byte = [0];
    changed.read_exact(&mut byte).unwrap();
    changed.seek(SeekFrom::Start(512)).unwrap();
    changed.write_all(&[byte[0] ^ 0x80]).unwrap();
    changed.sync_all().unwrap();
    changed
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(changed);
    let error = collection.validate_snapshot().unwrap_err();
    assert!(matches!(
        error,
        evidence_access::datasource_service::CollectionPlanError::Io(error)
            if error.kind() == std::io::ErrorKind::InvalidData
    ));
    assert!(
        evidence_access::storage_pools::discover_mdraid_from_collection(
            &collection,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .is_err()
    );
    assert!(open_mdraid_reader(&plans[0], &cancel).is_err());
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
