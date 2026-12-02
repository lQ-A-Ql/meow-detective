use super::*;

#[test]
fn flat_vmdk_freezes_native_logical_bytes_and_every_backing_member() {
    let fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/vmdk");
    let descriptor = fixture.root.path().join("medium-flat.vmdk");
    let extent = fixture.root.path().join("medium-flat.bin");
    std::fs::copy(source.join("medium-flat.vmdk"), &descriptor).unwrap();
    std::fs::copy(source.join("medium-flat.bin"), &extent).unwrap();
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &descriptor,
    );
    assert_eq!(
        definition.source_kind,
        StructureBootstrapSourceKind::FlatVmdk
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "vmdk-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_eq!(result.logical.logical_size, 524288);
    assert_eq!(
        result.logical.logical_sha256,
        "dec400ceb2ff73e2f51c75323e14310c3bb8b7ea94315975eac644835d3e95a1"
    );
    assert_eq!(result.physical.members.len(), 2);
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    let locator: serde_json::Value = serde_json::from_str(&stored.locator_json).unwrap();
    for (entry, member) in locator["snapshot"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&result.physical.members)
    {
        let path = PathBuf::from(entry[0].as_str().unwrap());
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(member.sha256, hex::encode(Sha256::digest(&bytes)));
        assert_eq!(member.byte_length, bytes.len() as u64);
    }
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert!(content.container_sha256.is_none());
    assert_eq!(content.container_sha256_status, DigestVerification::Missing);
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    let (binding, _) =
        persistence_source::detail::read_physical_content(&control, &result.capture.source)
            .unwrap();
    assert_eq!(binding.backing_paths.len(), 2);
    assert!(binding
        .backing_paths
        .contains(&descriptor.canonicalize().unwrap()));
    assert!(binding
        .backing_paths
        .contains(&extent.canonicalize().unwrap()));
    assert_eq!(binding.logical_sha256, result.logical.logical_sha256);
}

#[test]
fn vmdk_extent_changes_after_authorization_cannot_publish_a_revision() {
    let fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/vmdk");
    let descriptor = fixture.root.path().join("medium-flat.vmdk");
    let extent = fixture.root.path().join("medium-flat.bin");
    std::fs::copy(source.join("medium-flat.vmdk"), &descriptor).unwrap();
    std::fs::copy(source.join("medium-flat.bin"), &extent).unwrap();
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &descriptor,
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(&extent)
        .unwrap()
        .write_all(b"changed extent")
        .unwrap();
    assert_failure(
        execute_structure_intake(fixture.execution(
            &definition,
            "vmdk-changed",
            &AtomicBool::new(false),
        ))
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
}

#[test]
fn native_fixed_vhd_reader_preserves_payload_and_container_identities_separately() {
    let fixture = Fixture::new();
    let logical = testing::builders::ext4::minimal_ext4_image();
    let size = logical.len() as u64;
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&size.to_be_bytes());
    footer[48..56].copy_from_slice(&size.to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|byte| u32::from(*byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    let mut physical = logical.clone();
    physical.extend_from_slice(&footer);
    let path = fixture.root.path().join("fixed.vhd");
    std::fs::write(&path, &physical).unwrap();
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    assert_eq!(
        definition.source_kind,
        StructureBootstrapSourceKind::VirtualDiskFile
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "fixed-vhd-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    let logical_digest = hex::encode(Sha256::digest(logical));
    let physical_digest = hex::encode(Sha256::digest(physical));
    assert_eq!(result.logical.logical_size, size);
    assert_eq!(result.logical.logical_sha256, logical_digest);
    assert_eq!(result.physical.members[0].sha256, physical_digest);
    assert_ne!(logical_digest, physical_digest);
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(
        content.container_sha256.as_deref(),
        Some(physical_digest.as_str())
    );
    assert_eq!(
        content.logical_sha256.as_deref(),
        Some(logical_digest.as_str())
    );
}
