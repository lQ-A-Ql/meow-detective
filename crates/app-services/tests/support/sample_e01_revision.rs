pub fn register(
    case_connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    source_connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    path: &std::path::Path,
) -> domain::structure::SourceRevisionRef {
    let content = evidence_access::source_runtime::content::capture(
        path,
        &domain::DataSourceKind::E01,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let revision = persistence_sqlite::repositories::SourceRevisionRepo::new(case_connection)
        .bind(
            &case_id.0,
            &source_id.0,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new("sample-catalog").unwrap(),
                content.logical_size,
                Some(content.metadata_identity()),
            ),
            true,
        )
        .unwrap();
    evidence_access::source_runtime::content::persist_registered_content(
        source_connection,
        &revision,
        &content,
    )
    .unwrap();
    revision
}
