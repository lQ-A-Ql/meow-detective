use crate::control::identity::configure_source_identity;
use crate::repositories::{
    artifact_repo::ArtifactRepo, file_repo::FileRepo, timeline_repo::TimelineRepo,
};
use domain::{DataSourceId, FileEntryId};
use tempfile::TempDir;

#[test]
fn source_detail_repositories_fail_closed_without_fjall_storage() {
    let connection = crate::tests::fixtures::bare_source().unwrap();
    crate::migrations::runner::run_source_all(crate::session::read_conn(&connection)).unwrap();
    configure_source_identity(&connection, "source-1").unwrap();

    let source = DataSourceId("source-1".into());
    let repository = FileRepo::new(&connection);

    let error = repository.index_page(&source.0, "", 10).unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = repository
        .registry_log_companions(&source, "Windows/System32/config/SYSTEM")
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = repository
        .visit_all(Some(&source.0), |_| Ok(()))
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = repository.find_root_for_partition(&source, 0).unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = repository
        .find_mount_children_for_partition(&FileEntryId("root".into()), &source, 0)
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = ArtifactRepo::new(&connection).count().unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));

    let error = TimelineRepo::new(&connection).count().unwrap_err();
    assert!(error
        .to_string()
        .contains("source detail storage is missing"));
}

#[test]
fn configured_source_never_materializes_a_missing_generation_during_reads() {
    let temporary = TempDir::new().unwrap();
    let database_path = temporary.path().join("source.db");
    let connection =
        crate::control::opening::open_source_database(&database_path, "source-1").unwrap();

    let error = ArtifactRepo::new(&connection).count().unwrap_err();
    assert!(error
        .to_string()
        .contains("source generation directory is missing"));
    assert!(!temporary.path().join("source.fjall").exists());
}
