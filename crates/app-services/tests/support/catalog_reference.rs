pub fn from_published(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    revision: &domain::structure::SourceRevisionRef,
) -> domain::evidence_lineage::GenerationRef {
    super::source_generation::seal(
        connection,
        &domain::DataSourceId(revision.source_id.clone()),
    );
    let store = persistence_source::runtime::require_source_store_for_write(connection).unwrap();
    let native = persistence_source::runtime::ReadOnlyStorageRuntime::open(store.database().path())
        .unwrap()
        .source();
    source_kernel::source_runtime::read_scope::catalog_generation(revision, &native).unwrap()
}
