use domain::{DataSourceId, FileEntryId};
use evidence_access::file_service::{RangeContentReader, SourceReadSession};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use std::{io::Read, path::PathBuf};

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_FILE_ID"]
fn retained_source_file_reads_header_and_stream_from_one_registered_scope() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_ANALYSIS_CASE_ROOT").unwrap());
    let source = DataSourceId(std::env::var("FORENSICS_ANALYSIS_SOURCE_ID").unwrap());
    let file = FileEntryId(std::env::var("FORENSICS_FILE_ID").unwrap());
    let connection =
        persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let case = DataSourceRepo::new(&connection).case_id(&source).unwrap();
    let revision = SourceRevisionRepo::new(&connection)
        .current(&case.0, &source.0)
        .unwrap()
        .0;
    let handle = persistence_source::runtime::open_source_read_only(&root, &source.0).unwrap();
    let record = handle
        .catalog_get(&handle.snapshot(), &source.0, &file.0)
        .unwrap()
        .unwrap();
    eprintln!("REGISTERED_FILE {record:?}");
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        &connection,
        &root,
        &revision,
    )
    .unwrap();
    let mut session = SourceReadSession::open_bound(&root, scope).unwrap();
    let header = session.with_context(|context| context.read_file_header_by_id(&file, 4096));
    let stream = session
        .with_context(|context| context.open_file_range_by_id(&file))
        .map(|stream| {
            let mut bytes = [0; 4096];
            let mut stream: Box<dyn Read> = match stream {
                RangeContentReader::Seekable(reader) => reader,
                RangeContentReader::Streaming(reader) => reader,
            };
            stream.read_exact(&mut bytes).map(|_| bytes)
        });
    eprintln!(
        "HEADER_RESULT {:?}",
        header
            .as_ref()
            .map(|bytes| hex::encode(&bytes[..bytes.len().min(32)]))
    );
    eprintln!(
        "STREAM_RESULT {:?}",
        stream
            .as_ref()
            .map(|result| result.as_ref().map(|bytes| hex::encode(&bytes[..32])))
    );
    let header = header.unwrap();
    let stream = stream.unwrap().unwrap();
    assert_eq!(header, stream);
}
