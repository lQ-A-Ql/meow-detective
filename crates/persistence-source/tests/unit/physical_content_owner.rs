use super::*;

#[test]
fn physical_manifest_read_retains_its_store_until_the_read_owner_is_released() {
    let root = tempfile::tempdir().unwrap();
    let connection =
        crate::control::open_source_db(root.path(), &domain::DataSourceId("physical-owner".into()))
            .unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "physical-owner".into(),
        revision: 1,
    };
    let backing = root.path().join("evidence.raw");
    std::fs::write(&backing, b"actual evidence bytes").unwrap();
    let manifest = br#"{"source":"physical-owner","size":21}"#;
    let binding = PhysicalContentBinding {
        source: source.clone(),
        logical_size: 21,
        metadata_identity: "physical-identity".into(),
        manifest_sha256: hex::encode(Sha256::digest(manifest)),
        backing_paths: vec![backing],
    };
    write_physical_content(&connection, &binding, manifest).unwrap();
    let read = read_physical_content(&connection, &source).unwrap();
    assert_eq!(read.binding, binding);
    assert_eq!(read.manifest, manifest);
    let path = read.store.database().path().to_owned();
    assert!(crate::runtime::close_source_store_at_path(&path)
        .unwrap()
        .is_none());
    drop(read);
    let guard = crate::runtime::close_source_store_at_path(&path)
        .unwrap()
        .unwrap();
    assert!(read_physical_content(&connection, &source).is_err());
    drop(guard);
    assert_eq!(
        read_physical_content(&connection, &source).unwrap().binding,
        binding
    );
}
