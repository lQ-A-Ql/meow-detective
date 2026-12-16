use crate::{btrfs_fixture as btrfs, fixture, native};

use std::{io::Read, sync::atomic::AtomicBool};

use domain::{
    structure::{SourceRevisionContent, SourceRevisionRef, StorageObjectVersion},
    DataSourceId, DataSourceKind,
};
use evidence_access::source_runtime::SourceContent;
use evidence_core::FileSystemReader;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use sha2::{Digest, Sha256};

fn byte_digest(reader: &mut dyn Read) -> (u64, String) {
    let mut count = 0;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let length = reader.read(&mut buffer).unwrap();
        if length == 0 {
            break;
        }
        digest.update(&buffer[..length]);
        count += length as u64;
    }
    (count, hex::encode(digest.finalize()))
}

fn stored_version(case: &fixture::Fixture, source: &SourceRevisionRef) -> StorageObjectVersion {
    let version = StorageObjectRepo::new(&case.connection)
        .version_for_source(&source.case_id, &source.source_id)
        .unwrap()
        .unwrap();
    let (_, content) = SourceRevisionRepo::new(&case.connection)
        .current(&source.case_id, &source.source_id)
        .unwrap();
    assert_eq!(
        content.metadata_identity.as_deref(),
        Some(version.id.0.as_str())
    );
    version
}

fn assert_physical_metadata(
    case: &fixture::Fixture,
    version: &StorageObjectVersion,
    content: &SourceContent,
    encoded: &serde_json::Value,
) {
    content.validate_snapshot(&AtomicBool::new(false)).unwrap();
    assert_eq!(content.source_kind, DataSourceKind::Raw);
    assert_eq!(
        std::fs::metadata(&content.source_path).unwrap().len(),
        content.logical_size
    );
    assert_eq!(serde_json::to_value(content).unwrap(), *encoded);
    assert_eq!(
        encoded
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        ["sourcePath", "sourceKind", "logicalSize", "snapshot"].into()
    );
    let sources = DataSourceRepo::new(&case.connection);
    let parents = version
        .parent_source_revisions
        .iter()
        .filter(|parent| {
            let path = sources
                .source_path(&DataSourceId(parent.source_id.clone()))
                .unwrap();
            std::path::Path::new(&path) == std::path::Path::new(&content.source_path)
        })
        .collect::<Vec<_>>();
    let [parent] = parents.as_slice() else {
        panic!("physical metadata must identify one registered parent");
    };
    let (reference, revision) = SourceRevisionRepo::new(&case.connection)
        .current(&parent.case_id, &parent.source_id)
        .unwrap();
    assert_eq!(&reference, *parent);
    assert_eq!(
        revision,
        SourceRevisionContent::observed(
            revision.acquisition_id.clone(),
            content.logical_size,
            Some(content.metadata_identity()),
        )
    );
    let (registered, _permit) = evidence_access::source_runtime::load_registered_content(
        &case.connection,
        case.root.path(),
        parent,
    )
    .unwrap();
    assert_eq!(registered, *content);
}

#[test]
fn bare_physical_md_and_lvm_descriptors_keep_complete_reader_oracles_and_stored_identity() {
    for build in [native::NativeDerived::md, native::NativeDerived::lv] {
        let native = build();
        let capture = native.capture();
        let before = SourceRevisionRepo::new(&native.case.connection)
            .current(&capture.source.case_id, &capture.source.source_id)
            .unwrap();
        let version = stored_version(&native.case, &capture.source);
        let original = std::fs::read(&native.source.source_path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let mapping = match native.source.kind {
            DataSourceKind::MdRaid => {
                let plan = evidence_access::storage_pools::read_mdraid_descriptor(
                    &native.source.source_path,
                )
                .unwrap();
                assert_eq!(
                    plan.source_content.len(),
                    version.parent_source_revisions.len()
                );
                for (index, input) in plan.source_content.iter().enumerate() {
                    assert_physical_metadata(
                        &native.case,
                        &version,
                        input.physical_manifest().unwrap(),
                        &json["sourceContent"][index],
                    );
                }
                assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
                evidence_access::storage_pools::mdraid_array_fingerprint(&plan).unwrap()
            }
            DataSourceKind::LvmLogicalVolume => {
                let plan =
                    evidence_access::storage_pools::read_lvm_descriptor(&native.source.source_path)
                        .unwrap();
                assert_eq!(plan.sources.len(), version.parent_source_revisions.len());
                for (index, source) in plan.sources.iter().enumerate() {
                    assert_physical_metadata(
                        &native.case,
                        &version,
                        source.content.physical_manifest().unwrap(),
                        &json["sources"][index]["content"],
                    );
                }
                assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
                evidence_access::storage_pools::lvm_volume_fingerprint(&plan).unwrap()
            }
            _ => panic!("native MD/LVM fixture"),
        };
        assert_eq!(mapping, version.mapping_sha256);
        let factory = evidence_access::source_runtime::open_factory_with_cancel(
            &native.source.source_path,
            &native.source.kind,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut reader = factory.open_reader().unwrap();
        assert_eq!(
            byte_digest(&mut *reader),
            (native.size, native.expected.into())
        );
        assert_eq!(
            SourceRevisionRepo::new(&native.case.connection)
                .current(&capture.source.case_id, &capture.source.source_id)
                .unwrap(),
            before
        );
        assert_eq!(stored_version(&native.case, &capture.source), version);
        assert_eq!(std::fs::read(&native.source.source_path).unwrap(), original);
    }
}

#[test]
fn bare_physical_btrfs_descriptor_keeps_complete_file_oracle_and_stored_identity() {
    let mut case = fixture::Fixture::new();
    let capture = btrfs::source(&mut case);
    let version = stored_version(&case, &capture.source);
    let before = SourceRevisionRepo::new(&case.connection)
        .current(&capture.source.case_id, &capture.source.source_id)
        .unwrap();
    let path = std::path::PathBuf::from(
        DataSourceRepo::new(&case.connection)
            .source_path(&DataSourceId(capture.source.source_id.clone()))
            .unwrap(),
    );
    let original = std::fs::read(&path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let plan = evidence_access::storage_pools::read_btrfs_pool_descriptor(&path).unwrap();
    assert_eq!(plan.members.len(), version.parent_source_revisions.len());
    for (index, member) in plan.members.iter().enumerate() {
        assert_physical_metadata(
            &case,
            &version,
            member.content.physical_manifest().unwrap(),
            &json["members"][index]["content"],
        );
    }
    assert_eq!(plan.fingerprint().unwrap(), version.mapping_sha256);
    assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
    let filesystem =
        evidence_access::storage_pools::open_btrfs_pool_filesystem(&plan, &AtomicBool::new(false))
            .unwrap();
    let mut reader = filesystem.open_file("evidence.bin").unwrap();
    let oracle = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/btrfs-pool/oracle.bin"),
    )
    .unwrap();
    assert_eq!(
        byte_digest(&mut reader),
        (
            oracle.len() as u64,
            "b2ab5867a14aaa6e9c51050667fe7417d01f4156bb84d263b01ce7ab69e9afa2".into()
        )
    );
    assert_eq!(
        SourceRevisionRepo::new(&case.connection)
            .current(&capture.source.case_id, &capture.source.source_id)
            .unwrap(),
        before
    );
    assert_eq!(stored_version(&case, &capture.source), version);
    assert_eq!(std::fs::read(&path).unwrap(), original);
}
