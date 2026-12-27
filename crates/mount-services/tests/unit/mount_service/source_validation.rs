use std::io::Write;

use domain::DataSourceKind;

use super::{validate_source_identity, validate_source_kind};

#[test]
fn mount_source_kind_is_limited_to_physical_image_readers() {
    assert!(validate_source_kind(&DataSourceKind::E01).is_ok());
    assert!(validate_source_kind(&DataSourceKind::Raw).is_ok());
    assert!(validate_source_kind(&DataSourceKind::LogicalDirectory).is_err());
    assert!(validate_source_kind(&DataSourceKind::CephRbd).is_err());
    assert!(validate_source_kind(&DataSourceKind::CephFs).is_err());
}

#[test]
fn mount_source_identity_rejects_a_changed_evidence_size() {
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/mount-source-validation");
    std::fs::create_dir_all(&workspace).unwrap();
    let mut source = tempfile::NamedTempFile::new_in(workspace).unwrap();
    source.write_all(b"evidence").unwrap();
    assert!(validate_source_identity(source.path(), Some(8)).is_ok());
    assert!(validate_source_identity(source.path(), None).is_ok());
    assert!(validate_source_identity(source.path(), Some(7)).is_err());
}
