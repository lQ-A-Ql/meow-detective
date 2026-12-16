use domain::{CaseId, DataSourceId};
use evidence_access::file_service;
use persistence_source::repositories::FileRepo;
use source_kernel::source_db as connection;
use std::{io::Read, path::Path, sync::Arc};

pub fn verify(
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    prepared: Arc<evidence_access::lvm::PreparedLvmFilesystem>,
    expected: &[u8],
) {
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..4 {
            let prepared = prepared.clone();
            workers.push(scope.spawn(move || {
                let case_connection =
                    connection::open_existing_case_db(&root.join("app.db")).unwrap();
                let control = persistence_source::SourceReadSession::open_registered(
                    &case_connection,
                    root,
                    source,
                )
                .unwrap();
                let partition =
                    evidence_access::partition_query_service::PartitionQueryRepo::new(&control)
                        .find_by_data_source(&source.0)
                        .unwrap();
                let filesystem = partition
                    .iter()
                    .find(|partition| partition.filesystem.as_deref() == Some("Ext4"))
                    .unwrap();
                let file = FileRepo::new(&control)
                    .find_by_partition_and_path(
                        source,
                        filesystem.partition_index as usize,
                        "evidence.bin",
                    )
                    .unwrap()
                    .unwrap();
                let reference =
                    persistence_sqlite::repositories::SourceRevisionRepo::new(&case_connection)
                        .current(&case.0, &source.0)
                        .unwrap()
                        .0;
                let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
                    &case_connection,
                    root,
                    &reference,
                )
                .unwrap();
                let mut context = file_service::SourceReadContext::new_bound(
                    &control,
                    &case_connection,
                    root,
                    scope,
                )
                .unwrap()
                .with_prepared_lvm(prepared);
                let header = context.read_file_header_by_id(&file.id, 1024).unwrap();
                assert_eq!(header, expected[..1024]);
                let mut reader = match context.open_file_range_by_id(&file.id).unwrap() {
                    file_service::RangeContentReader::Seekable(reader) => reader,
                    _ => panic!("prepared EXT4 file must be seekable"),
                };
                let mut actual = Vec::new();
                reader.read_to_end(&mut actual).unwrap();
                assert_eq!(actual, expected);
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
}
