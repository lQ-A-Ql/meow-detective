use app_services::cases as case_service;
use domain::{
    structure::{AcquisitionId, SourceRevisionContent},
    DataSource, DataSourceId, DataSourceKind,
};
use evidence_access::file_service;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use source_reconstruction::cluster_service;
use std::{fs::File, io::Read, path::PathBuf, sync::atomic::AtomicBool};

#[path = "support/registered_block_verification.rs"]
mod registered_block_verification;
#[path = "support/registered_lvm_on_md.rs"]
mod registered_lvm_on_md;
#[path = "support/source_header.rs"]
mod source_header;

fn exercise(name: &str, filesystem: &str) {
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small");
    let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces");
    std::fs::create_dir_all(&scratch).unwrap();
    let workspace = tempfile::tempdir_in(scratch).unwrap();
    let folder = fixtures.join("storage-combinations").join(name);
    let paths = (0..2)
        .map(|index| {
            let path = workspace.path().join(format!("member-{index}.raw"));
            std::io::copy(
                &mut flate2::read::GzDecoder::new(
                    File::open(folder.join(format!("member-{index}.raw.gz"))).unwrap(),
                ),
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
    let arrays = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(arrays.len(), 1);
    let array = &arrays[0];
    let cancel = AtomicBool::new(false);
    let mut logical = cluster_service::open_mdraid_reader(array, &cancel).unwrap();
    let mut digest = Sha256::new();
    let mut bytes = vec![0; 1024 * 1024];
    loop {
        let count = logical.read(&mut bytes).unwrap();
        if count == 0 {
            break;
        }
        digest.update(&bytes[..count]);
    }
    let native_digest = std::fs::read_to_string(folder.join("logical.sha256")).unwrap();
    assert_eq!(
        hex::encode(digest.finalize()),
        native_digest.split_whitespace().next().unwrap()
    );
    drop(logical);
    let case = case_service::create_case(workspace.path(), name, None).unwrap();
    let mut connection = case.write_session().unwrap();
    let mut inputs = Vec::new();
    for (index, content) in array.source_content.iter().enumerate() {
        let content = content.physical_manifest().unwrap();
        let id = DataSourceId(format!("physical-{index}"));
        DataSourceRepo::new(&*connection)
            .insert_with_storage(
                &case.meta.id,
                &DataSource {
                    id: id.clone(),
                    name: id.0.clone(),
                    kind: content.source_kind.clone(),
                    source_path: PathBuf::from(&content.source_path),
                    imported_at: chrono::Utc::now(),
                    provenance: Default::default(),
                },
                &persistence_source::control::source_storage(&(id.clone()).0, None, None),
            )
            .unwrap();
        let reference = SourceRevisionRepo::new(&*connection)
            .bind(
                &case.meta.id.0,
                &id.0,
                &SourceRevisionContent::observed(
                    AcquisitionId(format!("capture-{index}")),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )
            .unwrap();
        let control =
            persistence_source::SourceWriteSession::open_or_create(&case.case_root, &id).unwrap();
        evidence_access::source_runtime::persist_registered_content(&control, &reference, content)
            .unwrap();
        inputs.push(reference);
    }
    let mut foreign = inputs.clone();
    foreign[0].case_id = uuid::Uuid::new_v4().to_string();
    assert!(cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        array,
        &foreign,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None
    )
    .is_err());
    let source = cluster_service::materialize_mdraid_array_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        array,
        &inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    let native =
        persistence_source::runtime::open_source_read_only(&case.case_root, &source.id.0).unwrap();
    let partitions = native
        .partition_list_by_source(
            &native.snapshot(),
            &source.id.0,
            None,
            persistence_source::store::ScanDirection::Forward,
            16,
        )
        .unwrap();
    let partition = partitions
        .records
        .iter()
        .find(|partition| partition.filesystem.as_deref() == Some(filesystem))
        .unwrap();
    let source_connection = persistence_source::SourceWriteSession::open_registered(
        &*connection,
        &case.case_root,
        &source.id,
    )
    .unwrap();
    let file = FileRepo::new(&source_connection)
        .find_by_partition_and_path(
            &source.id,
            partition.partition_index as usize,
            "evidence.bin",
        )
        .unwrap()
        .unwrap();
    let expected = std::fs::read(fixtures.join("mdraid/oracle.bin")).unwrap();
    assert_eq!(
        source_header::read(
            &*connection,
            &case.case_root,
            &case.meta.id,
            &source.id,
            &file.id,
            512
        )
        .unwrap(),
        expected[..512]
    );
    let reference = SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap()
        .0;
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &*connection,
        &case.case_root,
        &reference,
    )
    .unwrap();
    let mut context = file_service::SourceReadContext::new_bound(
        &source_connection,
        &*connection,
        &case.case_root,
        scope,
    )
    .unwrap();
    let mut reader = match context.open_file_range_by_id(&file.id).unwrap() {
        file_service::RangeContentReader::Seekable(reader) => reader,
        _ => panic!("native filesystem content must be seekable"),
    };
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    let range = file_service::read_file_bytes_for_case(&mut context, &file.id, 65530, 27).unwrap();
    assert_eq!(range, expected[65530..65557]);
    drop(reader);
    drop(context);
    let reference = SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &source.id.0)
        .unwrap()
        .0;
    let (receipt, stats) = registered_block_verification::verify_range(
        &*connection,
        &case.case_root,
        &reference,
        domain::structure::ByteRange::new(partition.offset, partition.length.min(4096)).unwrap(),
        false,
        domain::structure::StructureAttemptRef {
            attempt_id: format!("combination-{name}"),
            owner: "native-combination".into(),
        },
    );
    assert_eq!(stats.verified_bytes, receipt.bytes_verified);
    for input in &inputs {
        assert!(receipt.dependency_revisions.contains(input));
    }
    let mapping = evidence_access::structure_access::plan_registered_md_mapping(
        &*connection,
        &reference,
        domain::structure::ByteRange::new(0, 4096).unwrap(),
        &cancel,
    )
    .unwrap();
    assert!(!mapping.members.is_empty());
    if name == "md-lvm-ext4" {
        registered_lvm_on_md::verify_registered_lvm_on_md(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &source.id,
            &inputs,
            &expected,
        );
    }
}

#[test]
fn native_md_gpt_ext4_matches_full_disk_and_file_oracles() {
    exercise("md-gpt-ext4", "Ext4");
}

#[test]
fn native_md_lvm_ext4_matches_full_disk_and_file_oracles() {
    exercise("md-lvm-ext4", "Ext4");
}

#[test]
fn native_md_xfs_matches_full_disk_and_file_oracles() {
    exercise("md-xfs", "XFS");
}

#[test]
fn native_md_btrfs_matches_full_disk_and_file_oracles() {
    exercise("md-btrfs", "Btrfs");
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
