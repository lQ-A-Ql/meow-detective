pub fn from_published(
    connection: &rusqlite::Connection,
    revision: &domain::structure::SourceRevisionRef,
) -> domain::evidence_lineage::GenerationRef {
    super::source_generation::seal(
        connection,
        &domain::DataSourceId(revision.source_id.clone()),
    );
    let store = persistence_source::detail::require_source_store(connection).unwrap();
    let native =
        source_kernel::storage_runtime::ReadOnlyStorageRuntime::open(store.database().path())
            .unwrap()
            .source();
    source_kernel::source_runtime::read_scope::catalog_generation(revision, &native).unwrap()
}
