#[macro_export]
macro_rules! native_source_test_support {
    () => {
        mod test_support {
            #![allow(dead_code)]

            use persistence_source::SourceWriteSession;

            pub(crate) struct NativeSourceFixture {
                _root: tempfile::TempDir,
                pub(crate) connection: SourceWriteSession,
                pub(crate) source_id: String,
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
                    persistence_source::repositories::datasource_repo::DataSourceRepo::new(
                        &connection,
                    )
                    .upsert_source_local_metadata(
                        &domain::CaseId(case_id.to_owned()),
                        &domain::DataSource {
                            id: domain::DataSourceId(source_id.to_owned()),
                            name: source_id.to_owned(),
                            kind: domain::DataSourceKind::LogicalDirectory,
                            source_path: "evidence".into(),
                            imported_at: "2026-01-01T00:00:00Z".parse().unwrap(),
                            provenance: domain::DataSourceProvenance::unknown(),
                        },
                    )
                    .expect("register native source");
                    let fixture = Self {
                        _root: root,
                        connection,
                        source_id: source_id.to_owned(),
                    };
                    mark_source_projection_complete(&fixture.connection, source_id);
                    fixture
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
                connection: &SourceWriteSession,
                source_id: &str,
            ) {
                let store = persistence_source::runtime::open_store_for_write(connection)
                    .expect("open native source store")
                    .expect("configured native source store");
                let key = persistence_source::store::test_fixtures::encode_key(
                    "projection",
                    &[persistence_source::store::test_fixtures::KeyPart::Text(
                        source_id.to_owned(),
                    )],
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
                store
                    .write_envelope(
                        persistence_source::store::test_fixtures::KeyspaceName::Meta,
                        key,
                        &marker,
                        persistence_source::store::PersistMode::SyncAll,
                    )
                    .expect("mark source projection complete");
            }
        }
    };
}
