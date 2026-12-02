#[path = "support/target_control_btrfs.rs"]
mod btrfs;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_derived_fixture.rs"]
mod native;

use std::{io::Read, sync::atomic::AtomicBool};

use domain::{
    structure::{SourceRevisionRef, StorageObjectVersion},
    DataSourceId, DataSourceKind,
};
use evidence_core::FileSystemReader;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    storage_object_repo::StorageObjectRepo,
};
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
                assert!(json["sourceContent"][0].get("logicalSha256").is_some());
                assert!(json["sourceContent"][0].get("identityKind").is_none());
                let plan =
                    evidence_access::mdraid::read_mdraid_descriptor(&native.source.source_path)
                        .unwrap();
                assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
                evidence_access::mdraid::mdraid_array_fingerprint(&plan).unwrap()
            }
            DataSourceKind::LvmLogicalVolume => {
                assert!(json["sources"][0]["content"].get("logicalSha256").is_some());
                assert!(json["sources"][0]["content"].get("identityKind").is_none());
                let plan =
                    evidence_access::lvm::read_lvm_descriptor(&native.source.source_path).unwrap();
                assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
                evidence_access::lvm::lvm_volume_fingerprint(&plan).unwrap()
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
    let case = fixture::Fixture::new();
    let capture = btrfs::source(&case);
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
    assert!(json["members"][0]["content"].get("logicalSha256").is_some());
    assert!(json["members"][0]["content"].get("identityKind").is_none());
    let plan = evidence_access::btrfs_pool::read_descriptor(&path).unwrap();
    assert_eq!(plan.fingerprint().unwrap(), version.mapping_sha256);
    assert_eq!(serde_json::to_vec_pretty(&plan).unwrap(), original);
    let filesystem =
        evidence_access::btrfs_pool::open_filesystem(&plan, &AtomicBool::new(false)).unwrap();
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
