use super::*;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

#[test]
fn metadata_errors_are_preserved_before_destination_creation() {
    let (_temporary, active, _evidence) = case_with_evidence();
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let root = tempfile::tempdir().unwrap();
            let parent_file = root.path().join("ordinary-file");
            std::fs::write(&parent_file, b"evidence").unwrap();
            let invalid = root.path().join("invalid\0path");
            for error in [
                reject_existing_target(&invalid, false).unwrap_err(),
                resolve_with_missing_tail(&invalid).unwrap_err(),
                prepare_destination(
                    &invalid,
                    false,
                    DestinationScope::ExternalCase {
                        case_conn: conn.read(),
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                )
                .unwrap_err(),
            ] {
                assert!(
                    matches!(error, FileServiceError::Io(ref error)
                    if error.kind() != std::io::ErrorKind::NotFound),
                    "{error:?}"
                );
            }
            assert!(prepare_destination(
                &parent_file.join("child").join("export.bin"),
                false,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .is_err());
            assert_eq!(std::fs::read(&parent_file).unwrap(), b"evidence");
            assert!(reject_existing_target(&root.path().join("missing"), false).is_ok());
            Ok(())
        })
        .unwrap();
}

#[test]
fn existing_files_and_directories_follow_overwrite_policy() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("file.bin");
    std::fs::write(&target, b"retained").unwrap();
    assert!(reject_existing_target(&target, false).is_err());
    assert!(reject_existing_target(&target, true).is_ok());
    assert!(reject_existing_target(root.path(), true).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"retained");
}

fn case_with_evidence() -> (
    tempfile::TempDir,
    source_kernel::active_case::ActiveCase,
    std::path::PathBuf,
) {
    let temporary = tempfile::TempDir::new().unwrap();
    let evidence = temporary.path().join("evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    let active =
        crate::tests::support::create_case(&temporary.path().join("cases"), "extraction-policy");
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let id = domain::DataSourceId("source-1".to_string());
            let source = domain::DataSource {
                id: id.clone(),
                name: "evidence".to_string(),
                kind: domain::DataSourceKind::LogicalDirectory,
                source_path: evidence.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };
            let mut storage =
                persistence_source::control::source_storage(&id.0, Some("windows"), None);
            storage.import_state = "ready".to_string();
            DataSourceRepo::new(conn).insert_with_storage(&active.meta.id, &source, &storage)
        })
        .unwrap();
    (temporary, active, evidence)
}

#[test]
fn external_export_rejects_case_workspace_and_evidence_tree() {
    let (_temporary, active, evidence) = case_with_evidence();
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let case_target = active.case_root.join("reports").join("file.bin");
            let case_error = prepare_destination(
                &case_target,
                false,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap_err();
            assert!(matches!(case_error, FileServiceError::Security(_)));

            let evidence_target = evidence.join("file.bin");
            let evidence_error = prepare_destination(
                &evidence_target,
                false,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap_err();
            assert!(matches!(evidence_error, FileServiceError::Security(_)));
            Ok(())
        })
        .unwrap();
}

#[test]
fn managed_export_stays_inside_case_and_external_export_stays_outside() {
    let (temporary, active, _evidence) = case_with_evidence();
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let managed_target = active.case_root.join("reports").join("bundle.bin");
            let prepared = prepare_destination(
                &managed_target,
                false,
                DestinationScope::CaseManaged {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap();
            assert!(prepared.starts_with(active.case_root.canonicalize().unwrap()));

            let external_target = temporary.path().join("exports").join("file.bin");
            let prepared = prepare_destination(
                &external_target,
                false,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap();
            assert!(prepared.starts_with(temporary.path().canonicalize().unwrap()));
            Ok(())
        })
        .unwrap();
}

#[test]
fn relative_and_symlink_destinations_are_rejected() {
    let (_temporary, active, _evidence) = case_with_evidence();
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let relative = prepare_destination(
                std::path::Path::new("relative.bin"),
                false,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap_err();
            assert!(matches!(relative, FileServiceError::InvalidInput(_)));

            #[cfg(unix)]
            {
                let temporary = tempfile::TempDir::new().unwrap();
                let real = temporary.path().join("real.bin");
                let link = temporary.path().join("link.bin");
                std::fs::write(&real, b"data").unwrap();
                std::os::unix::fs::symlink(&real, &link).unwrap();
                let error = prepare_destination(
                    &link,
                    true,
                    DestinationScope::ExternalCase {
                        case_conn: conn.read(),
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                )
                .unwrap_err();
                assert!(matches!(error, FileServiceError::Security(_)));
            }
            Ok(())
        })
        .unwrap();
}

#[cfg(windows)]
#[test]
fn windows_alternate_data_stream_destination_is_rejected() {
    let (_temporary, active, _evidence) = case_with_evidence();
    active
        .with_write(|conn| -> persistence_sqlite::DbResult<()> {
            let error = prepare_destination(
                std::path::Path::new(r"C:\evidence.E01:export"),
                true,
                DestinationScope::ExternalCase {
                    case_conn: conn.read(),
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                },
            )
            .unwrap_err();

            assert!(matches!(error, FileServiceError::Security(_)));
            Ok(())
        })
        .unwrap();
}
