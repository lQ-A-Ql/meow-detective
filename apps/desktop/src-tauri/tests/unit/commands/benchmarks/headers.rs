use super::{
    config::RunConfig,
    metrics::{measure, ScenarioCounters},
    native_fixture::NativeFixture,
};

pub(super) fn run(config: &RunConfig) -> serde_json::Value {
    let fixture = NativeFixture::new(1, config.scale.header_files);
    let files = fixture.files(0);
    assert_eq!(files.len(), config.scale.header_files);
    let root = &fixture.active.case_root;
    let connection = persistence_sqlite::CaseReadSession::open(&fixture.active.db_path()).unwrap();
    let (revision, _) = persistence_sqlite::repositories::SourceRevisionRepo::new(&connection)
        .current(&fixture.active.meta.id.0, &fixture.sources[0].0)
        .unwrap();
    measure(
        config,
        "file_header_reads",
        serde_json::json!({"files": files.len(), "sources": 1, "headerBytes": 64}),
        || {
            let scope = evidence_access::source_runtime::acquire_catalog_scope(
                &connection,
                root,
                &revision,
            )
            .unwrap();
            let mut headers =
                evidence_access::file_service::SourceReadSession::open_bound(root, scope).unwrap();
            for file in &files {
                let bytes = headers
                    .with_context(|context| context.read_file_header_by_id(&file.id, 64))
                    .unwrap();
                assert!(bytes.starts_with(b"benchmark content "));
            }
            ScenarioCounters {
                files_scanned: Some(files.len() as u64),
                ..Default::default()
            }
        },
    )
}
