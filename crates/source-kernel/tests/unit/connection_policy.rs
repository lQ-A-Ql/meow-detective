use domain::DataSourceId;
use persistence_source::control::{self as source_db};
use persistence_source::publication::{
    finalize_source_build_db, open_fresh_source_build_db, publish_source_build_db,
};
use persistence_source::repositories::source_meta_repo::SourceMetaRepo;
use persistence_source::staging::StagingSession;
use persistence_source::{SourceReadAccess, SourceReadSession};

fn policy_row(role: &str, policy: impl serde::Serialize) -> serde_json::Value {
    let mut result = serde_json::to_value(policy).unwrap();
    result["role"] = role.into();
    result
}

fn observe(role: &str, session: &(impl SourceReadAccess + ?Sized)) -> serde_json::Value {
    policy_row(
        role,
        persistence_source::test_fixtures::connection_policy(session).unwrap(),
    )
}

#[test]
fn connection_pragmas_preserve_durable_source_and_disposable_staging_policies() {
    let temp = tempfile::tempdir().unwrap();
    let source = source_db::open_source_db(temp.path(), &DataSourceId("ordinary".into())).unwrap();
    let build = open_fresh_source_build_db(
        temp.path(),
        &DataSourceId("build".into()),
        "11111111-1111-4111-8111-111111111111",
    )
    .unwrap();
    let staging = StagingSession::open_partition(temp.path(), "source", 1).unwrap();
    let read_only = SourceReadSession::open_at_path(&source_db::source_db_path(
        temp.path(),
        &DataSourceId("ordinary".into()),
    ))
    .unwrap();
    let read_only_policy =
        persistence_source::test_fixtures::connection_policy(&read_only).unwrap();
    assert!(read_only_policy.query_only);
    let rows = [
        observe("source", &source),
        observe("source-build", &build),
        policy_row("enum-staging", staging.connection_policy().unwrap()),
        policy_row("published-read-only", read_only_policy),
    ];
    assert_eq!(rows[0]["synchronous"], 1);
    assert_eq!(rows[1]["synchronous"], 1);
    assert_eq!(rows[0]["journal_mode"], "wal");
    assert_eq!(rows[1]["wal_autocheckpoint"], 16 * 1024);
    assert_eq!(rows[2]["page_size"], 8192);
    assert_eq!(rows[2]["synchronous"], 0);
    assert_eq!(rows[2]["cache_size"], -16 * 1024);
    assert!(persistence_source::test_fixtures::probe_read_only_write(&read_only).is_err());
    println!(
        "[s4-connection-policy] {}",
        serde_json::json!({"connections": rows,
        "scope": "connection PRAGMAs only; WAL/TEMP peaks and physical I/O not measured"})
    );
}

#[test]
fn busy_checkpoint_prevents_build_sealing_and_publication_then_retry_succeeds() {
    let temp = tempfile::tempdir().unwrap();
    let source = DataSourceId("checkpoint-busy".into());
    let attempt = "11111111-1111-4111-8111-111111111111";
    let build_path =
        persistence_source::publication::source_build_db_path(temp.path(), &source, attempt)
            .unwrap();
    let writer = open_fresh_source_build_db(temp.path(), &source, attempt).unwrap();
    persistence_source::test_fixtures::disable_busy_wait(&writer).unwrap();
    SourceMetaRepo::new(&writer)
        .write("payload", "first")
        .unwrap();
    let mut reader = SourceReadSession::open_at_path(&build_path).unwrap();
    reader.begin_snapshot().unwrap();
    assert_eq!(
        SourceMetaRepo::new(&reader)
            .read("payload")
            .unwrap()
            .as_deref(),
        Some("first")
    );
    SourceMetaRepo::new(&writer)
        .write("payload", "second")
        .unwrap();
    let error = finalize_source_build_db(&writer).unwrap_err();
    assert!(error.to_string().contains("did not converge"));
    assert_eq!(
        SourceMetaRepo::new(&writer)
            .read("source.build.finalized")
            .unwrap(),
        None
    );
    assert!(publish_source_build_db(temp.path(), &source, attempt).is_err());
    assert!(!source_db::source_db_path(temp.path(), &source).exists());
    drop(reader);
    finalize_source_build_db(&writer).unwrap();
    drop(writer);
    let published = publish_source_build_db(temp.path(), &source, attempt).unwrap();
    let connection = SourceReadSession::open_at_path(&published).unwrap();
    assert_eq!(
        SourceMetaRepo::new(&connection)
            .read("payload")
            .unwrap()
            .as_deref(),
        Some("second")
    );
}
