use super::*;

#[test]
fn flat_vmdk_observation_preserves_native_bytes_and_metadata_members() {
    let mut fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/vmdk");
    let descriptor = fixture.root.path().join("medium-flat.vmdk");
    let extent = fixture.root.path().join("medium-flat.bin");
    std::fs::copy(source.join("medium-flat.vmdk"), &descriptor).unwrap();
    std::fs::copy(source.join("medium-flat.bin"), &extent).unwrap();
    let expected = std::fs::read(&extent).unwrap();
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
    assert_eq!(result.content.logical_size, 524288);
    assert_metadata_only_content(&result.content);
    assert_eq!(
        native_range(&descriptor, &DataSourceKind::Raw, 0, expected.len()),
        expected
    );
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    let locator: serde_json::Value = serde_json::from_str(&stored.locator_json).unwrap();
    let mut snapshot_paths = locator["snapshot"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| PathBuf::from(entry[0].as_str().unwrap()))
        .collect::<Vec<_>>();
    snapshot_paths.sort();
    for path in [&descriptor, &extent] {
        let path = path.canonicalize().unwrap();
        let length = std::fs::metadata(&path).unwrap().len();
        assert!(snapshot_paths.contains(&path));
        assert!(locator["snapshot"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry[0].as_str() == path.to_str() && entry[1].as_u64() == Some(length)));
    }
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(content, result.content);
    assert_metadata_only_content(&content);
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    let physical = persistence_source::repositories::physical_content_repo::read_physical_content(
        &control,
        &result.capture.source,
    )
    .unwrap();
    let binding = physical.binding;
    let mut backing_paths = binding.backing_paths.clone();
    backing_paths.sort();
    assert_eq!(backing_paths, snapshot_paths);
    assert_eq!(binding.backing_paths.len(), 2);
    assert_eq!(binding.logical_size, result.content.logical_size);
    assert_eq!(
        binding.metadata_identity,
        result.content.metadata_identity.clone().unwrap()
    );
}

#[test]
fn vmdk_extent_changes_after_authorization_cannot_publish_an_observation_revision() {
    let mut fixture = Fixture::new();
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
fn native_fixed_vhd_reader_preserves_payload_with_metadata_only_observation() {
    let mut fixture = Fixture::new();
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
    assert_eq!(result.content.logical_size, size);
    assert_metadata_only_content(&result.content);
    assert_eq!(
        native_range(&path, &DataSourceKind::Raw, 0, logical.len()),
        logical
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size + 512);
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(content, result.content);
    assert!(content.container_sha256.is_none());
    assert!(content.logical_sha256.is_none());
}
