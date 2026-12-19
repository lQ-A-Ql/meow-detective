use persistence_sqlite::DbResult;

pub fn enumerate(
    connection: &mut persistence_source::SourceWriteSession,
    id: &domain::DataSourceId,
    image: &std::path::Path,
    offset: u64,
    partition: usize,
) -> DbResult<evidence_access::file_service::EnumerationStats> {
    let name = format!("Partition {partition} (NTFS)");
    let source = domain::DataSource {
        id: id.clone(),
        name: name.clone(),
        kind: domain::DataSourceKind::E01,
        source_path: image.to_owned(),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let image = image.to_owned();
    evidence_access::datasource_service::enumerate_partition(
        connection,
        &source,
        partition,
        &name,
        std::sync::Arc::new(move || {
            fs_ntfs::NtfsReader::open(Box::new(image_e01::E01Reader::open(&image)?), offset)
                .map(|reader| Box::new(reader) as Box<dyn evidence_core::FileSystemReader + Send>)
                .map_err(Into::into)
        }),
        0,
        &std::sync::atomic::AtomicBool::new(false),
        None,
    )
}
