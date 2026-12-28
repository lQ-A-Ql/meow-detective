pub(crate) fn plugin_source() -> (tempfile::TempDir, persistence_source::SourceWriteSession) {
    let root = tempfile::tempdir().expect("create plugin source root");
    let session = persistence_source::control::open_source_db(
        root.path(),
        &domain::DataSourceId("source-1".into()),
    )
    .expect("open plugin source database");
    (root, session)
}

#[macro_export]
macro_rules! native_source_test_support {
    () => {
        mod test_support {
            #![allow(dead_code)]

            use domain::FileEntry;
            use persistence_source::{SourceWriteAccess, SourceWriteSession};
            use persistence_sqlite::CaseWriteSession;

            pub(crate) struct NativeSourceFixture {
                pub(crate) connection: SourceWriteSession,
                pub(crate) source_id: String,
                pub(crate) source_dir: std::path::PathBuf,
                _root: tempfile::TempDir,
            }

            impl NativeSourceFixture {
                pub(crate) fn new(source_id: &str, case_id: &str) -> Self {
                    let root = tempfile::tempdir().expect("create native source root");
                    let case_root = root.path().join("case");
                    std::fs::create_dir_all(case_root.join("artifacts/objects"))
                        .expect("create case artifact storage");
                    let source_dir = case_root.join("sources").join(source_id);
                    std::fs::create_dir_all(&source_dir).expect("create native source directory");
                    let database_path = source_dir.join("source.db");
                    let connection = SourceWriteSession::open_at_path(&database_path, source_id)
                        .expect("open native source database");
                    let source = domain::DataSource {
                        id: domain::DataSourceId(source_id.to_owned()),
                        name: source_id.to_owned(),
                        kind: domain::DataSourceKind::LogicalDirectory,
                        source_path: "evidence".into(),
                        imported_at: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                            .expect("parse fixture time")
                            .with_timezone(&chrono::Utc),
                        provenance: domain::DataSourceProvenance::unknown(),
                    };
                    persistence_source::repositories::DataSourceRepo::new(&connection)
                        .upsert_source_local_metadata(&domain::CaseId(case_id.to_owned()), &source)
                        .expect("register native source");
                    let fixture = Self {
                        _root: root,
                        connection,
                        source_id: source_id.to_owned(),
                        source_dir,
                    };
                    mark_source_projection_complete(&fixture.connection, source_id);
                    fixture
                }

                pub(crate) fn insert_files(&self, files: &[FileEntry]) {
                    persistence_source::repositories::FileRepo::new(&self.connection)
                        .insert_batch(files)
                        .expect("insert native catalog records");
                    self.refresh_generation();
                }

                pub(crate) fn seal(&self) {
                    self.refresh_generation();
                }

                fn refresh_generation(&self) {
                    let store = persistence_source::runtime::open_store_for_write(&self.connection)
                        .expect("open native source store")
                        .expect("configured native source store");
                    persistence_source::store::replace_source_generation(
                        &store,
                        &self.source_id,
                        "fixture",
                        &"a".repeat(64),
                    )
                    .expect("seal native source fixture");
                    drop(store);
                    mark_source_projection_complete(&self.connection, &self.source_id);
                }
            }

            pub(crate) fn mark_source_projection_complete(
                connection: &(impl SourceWriteAccess + ?Sized),
                source_id: &str,
            ) {
                let store = persistence_source::runtime::open_store_for_write(connection)
                    .expect("open native source store")
                    .expect("configured native source store");
                let key = persistence_source::test_fixtures::encode_key(
                    "projection",
                    &[persistence_source::test_fixtures::KeyPart::Text(
                        source_id.to_owned(),
                    )],
                )
                .expect("encode projection key");
                let marker = persistence_source::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{source_id}"),
                    source_id,
                    1,
                    source_id.as_bytes().to_vec(),
                );
                store
                    .write_envelope(
                        persistence_source::test_fixtures::KeyspaceName::Meta,
                        key,
                        &marker,
                        persistence_source::store::PersistMode::SyncAll,
                    )
                    .expect("mark source projection complete");
            }

            pub(crate) fn create_case(
                root: &std::path::Path,
                name: &str,
            ) -> (domain::CaseMeta, std::path::PathBuf, CaseWriteSession) {
                let case_root = root.join(name);
                std::fs::create_dir_all(&case_root).expect("create case root");
                let connection = CaseWriteSession::open_or_create(&case_root.join("app.db"))
                    .expect("open case database");
                connection.run_migrations().expect("run case migrations");
                let now = chrono::Utc::now();
                let case = domain::CaseMeta {
                    id: domain::CaseId(uuid::Uuid::new_v4().to_string()),
                    name: name.to_owned(),
                    number: None,
                    examiner: None,
                    notes: None,
                    created_at: now,
                    updated_at: now,
                };
                persistence_sqlite::repositories::CaseRepo::new(&connection)
                    .create(&case)
                    .expect("insert case row");
                (case, case_root, connection)
            }
        }
    };
}
