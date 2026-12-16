pub fn query(handle: &persistence_fjall::SourceReadHandle) {
    use persistence_fjall::*;
    let catalog: ReadCatalogRecordStore = CatalogRecordStore::from_read_handle(handle);
    let artifact: ReadArtifactRecordStore = ArtifactRecordStore::from_read_handle(handle);
    let timeline: ReadTimelineRecordStore = TimelineRecordStore::from_read_handle(handle);
    let parser: ReadParserRecordStore = ParserRecordStore::from_read_handle(handle);
    let partition: ReadPartitionRecordStore = PartitionRecordStore::from_read_handle(handle);
    let recovery: ReadDeletedRecoveryRecordStore =
        DeletedRecoveryRecordStore::from_read_handle(handle);
    let snapshot = handle.read_snapshot();
    let _ = catalog.get(&snapshot, "source", "file");
    let _ = catalog.list_all_bounded(&snapshot, "source", None, ScanDirection::Forward, 1, 4096);
    let _ = artifact.list_by_source_object(
        &snapshot,
        "source",
        "file",
        None,
        ScanDirection::Forward,
        1,
    );
    let _ = timeline.list_by_source_object(
        &snapshot,
        "source",
        "file",
        None,
        ScanDirection::Forward,
        1,
    );
    let _ = parser.get(&snapshot, "source", "parser");
    let _ = partition.get(&snapshot, "source", "partition");
    let _ = recovery.get_scan(&snapshot, "source", "scan");
}
