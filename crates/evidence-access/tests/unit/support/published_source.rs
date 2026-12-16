use domain::structure::{AcquisitionId, SourceRevisionContent};
use persistence_source::SourceWriteAccess;
use persistence_sqlite::repositories::{
    case_repo::CaseRepo, datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

pub(crate) fn publish_source(
    source_connection: &(impl SourceWriteAccess + ?Sized),
    logical_size: u64,
) -> persistence_sqlite::CaseWriteSession {
    let root = source_connection.case_root().unwrap().unwrap();
    let source_id = domain::DataSourceId(
        persistence_source::control::identity::source_id(source_connection)
            .unwrap()
            .unwrap(),
    );
    let sources =
        persistence_source::repositories::datasource_repo::DataSourceRepo::new(source_connection);
    let case_id = sources.case_id(&source_id).unwrap();
    let source = sources
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == source_id)
        .unwrap();
    let connection =
        persistence_sqlite::CaseWriteSession::open_or_create(&root.join("app.db")).unwrap();
    connection.run_migrations().unwrap();
    CaseRepo::new(&connection)
        .create(&domain::CaseMeta {
            id: case_id.clone(),
            name: "Published source reads".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    let mut storage = persistence_source::control::source_storage(&source_id.0, None, None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&connection)
        .insert_with_storage(&case_id, &source, &storage)
        .unwrap();
    let store = persistence_source::runtime::require_source_store(source_connection).unwrap();
    let manifest = persistence_source::store::read_source_generation_manifest_at_path(
        store.path(),
        &source_id.0,
    )
    .unwrap();
    let content = matches!(
        source.kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    )
    .then(|| {
        crate::source_runtime::content::capture(
            &source.source_path,
            &source.kind,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
    });
    let reference = SourceRevisionRepo::new(&connection)
        .bind(
            &case_id.0,
            &source_id.0,
            &SourceRevisionContent::observed(
                AcquisitionId(source_id.0.clone()),
                content
                    .as_ref()
                    .map_or(logical_size, |content| content.logical_size),
                Some(match &content {
                    Some(content) => content.metadata_identity(),
                    None => format!("source-catalog:{}", manifest.immutable_data_digest),
                }),
            ),
            true,
        )
        .unwrap();
    if let Some(content) = &content {
        crate::source_runtime::content::persist_registered_content(
            source_connection,
            &reference,
            content,
        )
        .unwrap();
    }
    connection
}
