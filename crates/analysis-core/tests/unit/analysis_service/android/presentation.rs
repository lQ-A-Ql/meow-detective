use super::*;
use domain::analysis_query::AnalysisParseStatusDto;
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntryId,
};
use persistence_sqlite::repositories::{case_repo::CaseRepo, datasource_repo::DataSourceRepo};
crate::native_source_test_support!();

struct Fixture {
    root: tempfile::TempDir,
    case: persistence_sqlite::CaseWriteSession,
    source: persistence_source::SourceWriteSession,
}

impl Fixture {
    fn new() -> Self {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/android-presentation");
        std::fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let case =
            persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db"))
                .unwrap();
        case.run_migrations().unwrap();
        let case_id = CaseId("case".into());
        CaseRepo::new(&case)
            .create(&domain::CaseMeta {
                id: case_id.clone(),
                name: "Android presentation".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            })
            .unwrap();
        let data_source = DataSource {
            id: DataSourceId("source".into()),
            name: "Android".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: root.path().join("evidence"),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        std::fs::create_dir_all(&data_source.source_path).unwrap();
        let mut storage =
            persistence_source::control::source_storage("source", Some("android"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&case)
            .insert_with_storage(&case_id, &data_source, &storage)
            .unwrap();
        let source =
            persistence_source::control::open_source_db(root.path(), &data_source.id).unwrap();
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(&source)
            .upsert_source_local_metadata(&case_id, &data_source)
            .unwrap();
        Self { root, case, source }
    }

    fn restrictions(&self, user: &str, bytes: Option<&[u8]>) {
        let path = format!("data/system/users/{user}/package-restrictions.xml");
        if let Some(bytes) = bytes {
            let file = self.root.path().join("evidence").join(&path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        }
        persistence_source::repositories::file_repo::FileRepo::new(&self.source)
            .insert_batch(&[FileEntry {
                id: FileEntryId(user.into()),
                parent_id: None,
                data_source_id: DataSourceId("source".into()),
                path,
                name: "package-restrictions.xml".into(),
                entry_type: EntryType::File,
                size: Some(bytes.map_or(10, |bytes| bytes.len() as u64)),
                ext: Some("xml".into()),
                deleted: false,
                hidden: false,
                system: false,
                read_only: false,
                archive: false,
                encrypted: false,
                created_at: None,
                modified_at: None,
                accessed_at: None,
                changed_at: None,
                hash_sha256: None,
                unix_mode: None,
            }])
            .unwrap();
    }

    fn reader(&self) -> SourceReadContext<'_> {
        let case_id = CaseId("case".into());
        let source_id = DataSourceId("source".into());
        let store = persistence_source::runtime::open_store_for_write(&self.source)
            .unwrap()
            .unwrap();
        test_support::mark_source_projection_complete(&self.source, "source");
        persistence_source::store::replace_source_generation(
            &store,
            "source",
            "android-presentations",
            &"a".repeat(64),
        )
        .unwrap();
        let reference =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                &self.case,
            )
            .bind(
                &case_id.0,
                &source_id.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId::new("android-presentations").unwrap(),
                    0,
                    Some("android-presentations".into()),
                ),
                true,
            )
            .unwrap();
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            &self.case,
            self.root.path(),
            &reference,
        )
        .unwrap();
        SourceReadContext::new_bound(&self.source, &self.case, self.root.path(), scope).unwrap()
    }
}

fn summary() -> AndroidPackageSummaryDto {
    AndroidPackageSummaryDto {
        result: None,
        status: AnalysisParseStatusDto::Parsed,
        total_count: 0,
        page_total: 0,
        packages: Vec::new(),
        warnings: vec!["prior warning".into()],
    }
}

#[test]
fn restrictions_keep_prior_warnings_and_file_diagnostics() {
    let fixture = Fixture::new();
    fixture.restrictions("0", Some(b"<broken"));
    fixture.restrictions("1", None);
    fixture.restrictions("invalid", Some(b"<package-restrictions/>"));
    let mut reader = fixture.reader();
    let mut summary = summary();
    hydrate_package_presentations(&fixture.source, &mut reader, &mut summary).unwrap();
    assert!(summary
        .warnings
        .iter()
        .any(|warning| warning == "prior warning"));
    assert!(summary.warnings.iter().any(|warning| {
        warning.contains("users/invalid/") && warning.contains("Android user identifier is invalid")
    }));
    for user in ["0", "1", "invalid"] {
        assert!(
            summary
                .warnings
                .iter()
                .any(|warning| warning.contains(&format!("users/{user}/"))),
            "{:?}",
            summary.warnings
        );
    }
}

#[test]
fn cancellation_and_missing_source_registration_abort_hydration() {
    let fixture = Fixture::new();
    let mut reader = fixture.reader();
    let control =
        std::sync::Arc::new(persistence_sqlite::read_operation::ReadCancellation::default());
    {
        let _scope = control.enter();
        control.cancel();
        assert!(matches!(
            hydrate_package_presentations(&fixture.source, &mut reader, &mut summary()),
            Err(AnalysisServiceError::Cancelled)
        ));
    }
    DataSourceRepo::new(&fixture.case)
        .delete_cascade_with_audit(
            &DataSourceId("source".into()),
            "remove presentation fixture",
        )
        .unwrap();
    assert!(hydrate_package_presentations(&fixture.source, &mut reader, &mut summary()).is_err());
}
