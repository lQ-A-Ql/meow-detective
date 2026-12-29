use super::*;
use domain::{DataSourceKind, DataSourcePlatform};
use std::path::Path;

#[test]
fn import_source_config_classifies_logical_directory() {
    let tmp = tempfile::TempDir::new().unwrap();
    let evidence_dir = tmp.path().join("logical-evidence");
    std::fs::create_dir(&evidence_dir).unwrap();
    let config = prepare_import_source_config(
        &evidence_dir.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.source_path, evidence_dir);
    assert_eq!(config.source_name, "logical-evidence");
    assert_eq!(config.kind, DataSourceKind::LogicalDirectory);
    assert_eq!(config.mode, ImportSourceMode::LogicalDirectory);
    assert_eq!(config.staging_kind(), None);
}

#[test]
fn import_source_config_preserves_required_platform_and_optional_profile() {
    let tmp = tempfile::TempDir::new().unwrap();
    let evidence_dir = tmp.path().join("linux-logical");
    std::fs::create_dir(&evidence_dir).unwrap();
    let config = prepare_import_source_config(
        &evidence_dir.display().to_string(),
        DataSourcePlatform::Linux,
        Some("ubuntu-server".to_string()),
    )
    .unwrap();

    assert_eq!(config.platform, DataSourcePlatform::Linux);
    assert_eq!(config.profile.as_deref(), Some("ubuntu-server"));
    assert_eq!(config.source_path, evidence_dir);
}

#[test]
fn import_source_config_classifies_raw_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("disk.raw");
    std::fs::write(&source, b"not an e01 image").unwrap();
    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.source_path, source);
    assert_eq!(config.source_name, "disk.raw");
    assert_eq!(config.kind, DataSourceKind::Raw);
    assert_eq!(
        config.mode,
        ImportSourceMode::Image {
            staging_kind: "Raw"
        }
    );
    assert_eq!(config.staging_kind(), Some("Raw"));
}

#[test]
fn import_source_config_classifies_e01_by_name() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("capture.E01");
    std::fs::write(&source, b"short").unwrap();
    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.source_name, "capture.E01");
    assert_eq!(config.kind, DataSourceKind::E01);
    assert_eq!(
        config.mode,
        ImportSourceMode::Image {
            staging_kind: "E01"
        }
    );
    assert_eq!(config.staging_kind(), Some("E01"));
}

#[test]
fn import_source_config_accepts_explicit_local_disk_without_filesystem_metadata() {
    let config = prepare_import_source_config_with_kind(
        r"\\.\PhysicalDrive0",
        DataSourcePlatform::Windows,
        None,
        Some(DataSourceKind::LocalDisk),
    )
    .unwrap();

    assert_eq!(config.kind, DataSourceKind::LocalDisk);
    assert_eq!(config.source_path, Path::new(r"\\.\PhysicalDrive0"));
    assert_eq!(config.staging_kind(), Some("LocalDisk"));
}

#[test]
fn import_source_config_rejects_local_disk_for_linux_platform() {
    let error = prepare_import_source_config_with_kind(
        r"\\.\PhysicalDrive0",
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::LocalDisk),
    )
    .unwrap_err();

    assert!(matches!(
        error,
        ImportSourceConfigError::UnsupportedPlatform
    ));
}

#[test]
fn import_source_config_classifies_e01_by_magic() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("capture.bin");
    std::fs::write(&source, b"EVF\x09\x0d\x0a\xff\x00payload").unwrap();
    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.source_name, "capture.bin");
    assert_eq!(config.kind, DataSourceKind::E01);
    assert_eq!(config.staging_kind(), Some("E01"));
}

#[test]
fn import_source_config_classifies_tar_by_extension() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("collection.tar");
    std::fs::write(&source, b"not a complete tar archive").unwrap();

    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.kind, DataSourceKind::LogicalArchive);
    assert_eq!(config.mode, ImportSourceMode::LogicalArchive);
    assert_eq!(config.staging_kind(), None);
}

#[test]
fn import_source_config_classifies_gzip_by_magic_without_extension() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("collection.bin");
    std::fs::write(&source, [0x1f, 0x8b, 0x08, 0x00]).unwrap();

    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.kind, DataSourceKind::LogicalArchive);
    assert_eq!(config.mode, ImportSourceMode::LogicalArchive);
}

#[cfg(feature = "android")]
#[test]
fn import_source_config_classifies_android_sparse_by_magic() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("system.img");
    std::fs::write(&source, image_android::SPARSE_MAGIC.to_le_bytes()).unwrap();

    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Android,
        None,
    )
    .unwrap();

    assert_eq!(config.kind, DataSourceKind::AndroidSparse);
    assert!(matches!(config.mode, ImportSourceMode::Image { .. }));
    assert_eq!(config.staging_kind(), Some("AndroidSparse"));
}

#[cfg(not(feature = "android"))]
#[test]
fn disabled_android_rejects_the_platform_and_never_opens_sparse_as_raw() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("system.img");
    let path = source.to_str().unwrap();
    assert!(matches!(
        prepare_import_source_config(path, DataSourcePlatform::Android, None),
        Err(ImportSourceConfigError::AndroidUnavailable)
    ));
    std::fs::write(
        &source,
        evidence_core::image::ANDROID_SPARSE_MAGIC.to_le_bytes(),
    )
    .unwrap();
    assert!(matches!(
        prepare_import_source_config(path, DataSourcePlatform::Linux, None),
        Err(ImportSourceConfigError::AndroidSparsePlatformMismatch)
    ));
    let error = crate::source_runtime::open_factory(&source, &DataSourceKind::AndroidSparse)
        .err()
        .expect("an Android decoder must not be available");
    assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
}

#[test]
fn android_sparse_requires_the_android_platform() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("system.img");
    std::fs::write(
        &source,
        evidence_core::image::ANDROID_SPARSE_MAGIC.to_le_bytes(),
    )
    .unwrap();

    let error = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .expect_err("Android sparse source must not enter the Windows workflow");

    assert!(matches!(
        error,
        ImportSourceConfigError::AndroidSparsePlatformMismatch
    ));
    assert_eq!(
        domain::error::ServiceErrorCategory::category(&error),
        domain::error::ErrorCategory::Validation
    );
}

#[test]
fn import_source_config_classifies_tar_magic_without_extension() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("collection.bin");
    let mut header = [0u8; 512];
    header[257..262].copy_from_slice(b"ustar");
    std::fs::write(&source, header).unwrap();

    let config = prepare_import_source_config(
        &source.display().to_string(),
        DataSourcePlatform::Windows,
        None,
    )
    .unwrap();

    assert_eq!(config.kind, DataSourceKind::LogicalArchive);
    assert_eq!(config.mode, ImportSourceMode::LogicalArchive);
}

#[test]
fn import_source_config_classifies_common_archive_extensions() {
    let tmp = tempfile::TempDir::new().unwrap();
    for extension in ["tar.gz", "tgz", "gz"] {
        let source = tmp.path().join(format!("collection.{extension}"));
        std::fs::write(&source, b"archive payload").unwrap();
        let config = prepare_import_source_config(
            &source.display().to_string(),
            DataSourcePlatform::Windows,
            None,
        )
        .unwrap();
        assert_eq!(config.kind, DataSourceKind::LogicalArchive);
        assert_eq!(config.mode, ImportSourceMode::LogicalArchive);
    }
}

#[test]
fn import_source_config_rejects_missing_source() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source = tmp.path().join("missing.raw").display().to_string();
    let error =
        prepare_import_source_config(&source, DataSourcePlatform::Windows, None).unwrap_err();

    assert!(matches!(
        error,
        ImportSourceConfigError::MissingOrInaccessibleSource
    ));
    assert_eq!(
        domain::error::ServiceErrorCategory::category(&error),
        domain::error::ErrorCategory::Validation
    );
    assert_eq!(
        error.to_string(),
        "sourcePath must exist and be accessible before import"
    );
}
