mod published_source;
pub(crate) use published_source::publish_source;

/// Minimal case bootstrap shared by unit tests whose legacy helper lived in the
/// application-service `case_service` before the evidence layer moved out.
pub(crate) fn create_case(
    root: &std::path::Path,
    name: &str,
) -> source_kernel::active_case::ActiveCase {
    use chrono::Utc;
    use domain::{CaseId, CaseMeta};
    use persistence_sqlite::{open_or_create, repositories::case_repo::CaseRepo, runner};

    let case_root = root.join(name);
    for dir in ["evidence", "exports", "reports", "indexes", "cache", "logs"] {
        std::fs::create_dir_all(case_root.join(dir)).expect("create case directory");
    }
    let connection = open_or_create(&case_root.join("app.db")).expect("open case database");
    runner::run_all(&connection).expect("run case schema migrations");
    let now = Utc::now();
    let meta = CaseMeta {
        id: CaseId(uuid::Uuid::new_v4().to_string()),
        name: name.to_owned(),
        number: None,
        examiner: None,
        notes: None,
        created_at: now,
        updated_at: now,
    };
    CaseRepo::new(&connection)
        .create(&meta)
        .expect("create case record");
    source_kernel::storage_manifest::initialize_case(&case_root, &meta.id.0)
        .expect("initialize case storage manifest");
    source_kernel::active_case::ActiveCase::new(meta, case_root, connection)
}

#[macro_export]
macro_rules! native_source_test_support {
    () => {
        mod test_support {
            #![allow(dead_code)]

            use domain::FileEntry;
            use rusqlite::Connection;
            use std::ops::Deref;

            pub(crate) struct NativeSourceFixture {
                _root: tempfile::TempDir,
                pub(crate) connection: Connection,
                pub(crate) source_id: String,
                pub(crate) source_dir: std::path::PathBuf,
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
                    let connection = persistence_sqlite::open_or_create_source(&database_path)
                        .expect("open native source database");
                    persistence_source::control::identity::configure_source_identity(&connection, source_id)
                        .expect("configure native source identity");
                    persistence_source::control::generation::configure_source_fjall(&connection, &database_path)
                        .expect("configure native source details");
                    let evidence = root.path().join("evidence");
                    std::fs::create_dir(&evidence).expect("create logical evidence directory");
                    persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
                        &connection,
                    )
                        .upsert_source_local_metadata(
                            &domain::CaseId(case_id.to_owned()),
                            &domain::DataSource {
                                id: domain::DataSourceId(source_id.to_owned()),
                                name: source_id.to_owned(),
                                kind: domain::DataSourceKind::LogicalDirectory,
                                source_path: evidence,
                                imported_at: chrono::Utc::now(),
                                provenance: domain::DataSourceProvenance::unknown(),
                            },
                        )
                        .expect("register native source");
                    persistence_source::runtime::open_store_for_write(&connection)
                        .expect("initialize source storage").expect("configured source");
                    Self {
                        _root: root,
                        connection,
                        source_id: source_id.to_owned(),
                        source_dir,
                    }
                }

                pub(crate) fn insert_files(&self, files: &[FileEntry]) {
                    persistence_source::repositories::file_repo::FileRepo::new(&self.connection)
                        .insert_batch(files)
                        .expect("insert native catalog records");
                }

                pub(crate) fn seal(&self) {
                    mark_source_projection_complete(&self.connection, &self.source_id);
                }

                pub(crate) fn catalog_generation(&self) -> domain::evidence_lineage::GenerationRef {
                    let root = persistence_sqlite::connection::case_root_from_connection(&self.connection)
                        .unwrap().unwrap();
                    let connection = if root.join("app.db").exists() {
                        persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap()
                    } else {
                        $crate::tests::support::publish_source(&self.connection, 0)
                    };
                    let case = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&self.connection)
                        .case_id(&domain::DataSourceId(self.source_id.clone())).unwrap();
                    let reference = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&connection)
                        .current(&case.0, &self.source_id).unwrap().0;
                    source_kernel::source_runtime::read_scope::SourceReadScope::acquire(&root, &reference)
                        .unwrap().generation_ref().unwrap()
                }

            }

            impl Deref for NativeSourceFixture {
                type Target = Connection;

                fn deref(&self) -> &Self::Target {
                    &self.connection
                }
            }

            pub(crate) fn mark_source_projection_complete(
                connection: &Connection,
                source_id: &str,
            ) {
                let store = persistence_source::runtime::open_store_for_write(connection)
                    .expect("open native source store")
                    .expect("configured native source store");
                let key = persistence_source::store::test_fixtures::encode_key(
                    "projection",
                    &[persistence_source::store::test_fixtures::KeyPart::Text(source_id.to_owned())],
                )
                .expect("encode projection key");
                let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{source_id}"),
                    source_id,
                    1,
                    source_id.as_bytes().to_vec(),
                );
                let receipt = store
                    .write_envelope(
                        persistence_source::store::test_fixtures::KeyspaceName::Meta,
                        key,
                        &marker,
                        persistence_source::store::PersistMode::SyncAll,
                    )
                    .expect("mark source projection complete");
                persistence_source::store::seal_source_generation_with_control(
                    &store,
                    source_id,
                    "fixture",
                    &hex::encode(receipt.batch_digest),
                    &std::sync::atomic::AtomicBool::new(false),
                    |_, _| {},
                )
                .expect("seal native source fixture");
            }
        }
    };
}
