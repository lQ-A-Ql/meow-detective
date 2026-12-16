#[path = "support/evidence_case.rs"]
mod fixture;
#[path = "support/import_ntfs_fixture.rs"]
#[allow(dead_code)]
mod ntfs_fixture;

use app_services::evidence::export_carved_artifact;
use app_services::evidence::read_carved_artifact_range;
use app_services::evidence::search_carved_artifacts;
use app_services::tasks as evidence_tasks;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{
    carving::{CarvedExportRequest, CarvedRangeRequest, CarvedSearchRequest},
    evidence_task::{CarvingRequest, CarvingSummary, EvidenceTaskRequest, EvidenceTaskResult},
    DataSourceId, DataSourceKind,
};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use std::{io::Write, sync::atomic::AtomicBool};

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(&crc32fast::hash(&bytes[4..]).to_be_bytes());
    bytes
}

fn png() -> Vec<u8> {
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&1u32.to_be_bytes());
    header[4..8].copy_from_slice(&1u32.to_be_bytes());
    header[8] = 8;
    header[9] = 6;
    let mut compressor =
        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    compressor.write_all(&[0, 255, 0, 0, 255]).unwrap();
    [
        evidence_core::carving::PNG_SIGNATURE.to_vec(),
        chunk(b"IHDR", &header),
        chunk(b"IDAT", &compressor.finish().unwrap()),
        chunk(b"IEND", &[]),
    ]
    .concat()
}

fn request(
    connection: &impl persistence_sqlite::CaseReadAccess,
    case: &fixture::EvidenceCase,
    source: &str,
) -> CarvingRequest {
    CarvingRequest {
        source_revision: SourceRevisionRepo::new(connection)
            .current(&case.active.meta.id.0, source)
            .unwrap()
            .0,
        offset: None,
        length: None,
    }
}

fn execute(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case: &fixture::EvidenceCase,
    request: CarvingRequest,
    zip: bool,
    cancelled: &AtomicBool,
) -> Result<CarvingSummary, evidence_tasks::EvidenceTaskError> {
    let task_request = if zip {
        EvidenceTaskRequest::CarveZip(request.clone())
    } else {
        EvidenceTaskRequest::CarvePng(request.clone())
    };
    let plan = evidence_tasks::plan(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        task_request,
        None,
    )?;
    assert!(plan.launch);
    let result = evidence_tasks::execute_carving(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        &request,
        &plan.input,
        cancelled,
        &|_, _| {},
    )
    .map(|summary| {
        if zip {
            EvidenceTaskResult::CarveZip(summary)
        } else {
            EvidenceTaskResult::CarvePng(summary)
        }
    });
    evidence_tasks::finish(
        connection,
        &case.active.meta.id,
        &plan.task.task_id,
        &plan.input,
        &result,
    )?;
    match result {
        Ok(EvidenceTaskResult::CarvePng(summary) | EvidenceTaskResult::CarveZip(summary)) => {
            Ok(summary)
        }
        Err(error) => Err(error),
        _ => unreachable!(),
    }
}

#[test]
fn zip_task_persists_verified_structure_and_rejects_truncated_archive() {
    let case = fixture::EvidenceCase::new();
    let archive = {
        let mut cursor = std::io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut cursor);
        writer
            .start_file("evidence.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"source bytes").unwrap();
        writer.finish().unwrap();
        cursor.into_inner()
    };
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, [vec![0; 7], archive.clone(), vec![0; 3]].concat()).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "source", &path, DataSourceKind::Raw));
            let result = {
                let carving_request = request(connection, &case, "source");
                execute(
                    connection,
                    &case,
                    carving_request,
                    true,
                    &AtomicBool::new(false),
                )
            }
            .unwrap();
            assert_eq!(result.complete, 1);
            assert_eq!(result.artifacts[0].offset, 7);
            assert_eq!(result.artifacts[0].length, archive.len() as u64);
            assert_eq!(
                result.artifacts[0].validator_version,
                evidence_core::carving::ZIP_VALIDATOR_VERSION
            );
            let truncated = case.temp.path().join("truncated.raw");
            std::fs::write(&truncated, &archive[..archive.len() - 3]).unwrap();
            drop(case.source(connection, "truncated", &truncated, DataSourceKind::Raw));
            let result = {
                let carving_request = request(connection, &case, "truncated");
                execute(
                    connection,
                    &case,
                    carving_request,
                    true,
                    &AtomicBool::new(false),
                )
            }
            .unwrap();
            assert_eq!((result.partial, result.complete), (1, 0));
            Ok(())
        })
        .unwrap();
}

#[test]
fn writer_failure_rolls_back_artifacts_and_marks_the_task_failed() {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, png().repeat(130)).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.source(connection, "source", &path, DataSourceKind::Raw);
            persistence_source::test_fixtures::reject_carving_graph_nodes(&source).unwrap();
            drop(source);
            assert!({
                let carving_request = request(connection, &case, "source");
                execute(
                    connection,
                    &case,
                    carving_request,
                    false,
                    &AtomicBool::new(false),
                )
            }
            .is_err());
            let source = persistence_source::SourceReadSession::open_registered(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap();
            assert_eq!(ArtifactRepo::new(&source).count().unwrap(), 0);
            assert_eq!(
                persistence_source::test_fixtures::ceph_graph_node_count(&source).unwrap(),
                0
            );
            let state: String = persistence_sqlite::test_fixtures::evidence_task_state(connection)?;
            assert_eq!(state, "failed");
            Ok(())
        })
        .unwrap();
}

#[test]
fn carving_search_cursor_rejects_foreign_cases_new_artifacts_and_changed_evidence() {
    let case = fixture::EvidenceCase::new();
    let image = png();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, image.repeat(102)).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "source", &path, DataSourceKind::Raw));
            let mut first = request(connection, &case, "source");
            first.length = Some((image.len() * 101) as u64);
            assert_eq!(
                execute(connection, &case, first, false, &AtomicBool::new(false))
                    .unwrap()
                    .complete,
                101
            );
            let mut search = CarvedSearchRequest {
                data_source_id: "source".into(),
                query: String::new(),
                cursor: None,
            };
            let page = search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search,
            )
            .unwrap();
            assert_eq!(page.items.len(), 100);
            assert!(page.next_cursor.is_some());
            let mut foreign: serde_json::Value =
                infrastructure::paging::decode_opaque_cursor(page.next_cursor.as_ref().unwrap())
                    .unwrap();
            foreign["case"] = serde_json::json!("foreign-case");
            search.cursor = Some(infrastructure::paging::encode_opaque_cursor(&foreign).unwrap());
            assert!(search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search
            )
            .is_err());
            let mut last = request(connection, &case, "source");
            last.offset = Some((image.len() * 101) as u64);
            last.length = Some(image.len() as u64);
            execute(connection, &case, last, false, &AtomicBool::new(false)).unwrap();
            search.cursor = page.next_cursor;
            assert!(search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search
            )
            .is_err());
            search.cursor = None;
            search.query = "%".into();
            assert!(search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search
            )
            .unwrap()
            .items
            .is_empty());
            search.query.clear();
            search.cursor = search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search,
            )
            .unwrap()
            .next_cursor;
            std::fs::write(&path, [image.repeat(102), vec![0]].concat()).unwrap();
            assert!(search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &search
            )
            .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn png_task_keeps_source_identity_and_exports_exact_bytes_without_catalog_changes() {
    let case = fixture::EvidenceCase::new();
    let image = png();
    let bytes = [vec![0; 13], image.clone(), vec![0; 31]].concat();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, &bytes).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "source", &path, DataSourceKind::Raw));
            let input = request(connection, &case, "source");
            let result = execute(
                connection,
                &case,
                input.clone(),
                false,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!((result.complete, result.rejected), (1, 0));
            let artifact = &result.artifacts[0];
            assert_eq!(artifact.offset, 13);
            assert_eq!(artifact.length, image.len() as u64);
            assert_eq!(artifact.sha256, hex::encode(Sha256::digest(&image)));
            assert_eq!(artifact.source_revision, input.source_revision);
            assert!(artifact
                .input_fingerprint
                .starts_with(evidence_core::carving::PNG_VALIDATOR_VERSION));
            let replay = execute(connection, &case, input, false, &AtomicBool::new(false)).unwrap();
            assert_eq!(replay.artifacts[0].artifact_id, artifact.artifact_id);
            let source_id = DataSourceId("source".into());
            let source = persistence_source::SourceReadSession::open_registered(
                connection,
                &case.active.case_root,
                &source_id,
            )
            .unwrap();
            assert_eq!(ArtifactRepo::new(&source).count().unwrap(), 1);
            assert_eq!(
                persistence_source::test_fixtures::ceph_graph_node_count(&source).unwrap(),
                1
            );
            assert!(FileRepo::new(&source)
                .find_by_data_source(&source_id)
                .unwrap()
                .is_empty());
            assert_eq!(TimelineRepo::new(&source).count().unwrap(), 0);
            let found = search_carved_artifacts(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &CarvedSearchRequest {
                    data_source_id: "source".into(),
                    query: artifact.sha256[..12].into(),
                    cursor: None,
                },
            )
            .unwrap();
            assert_eq!(found.items, vec![artifact.clone()]);
            let preview = read_carved_artifact_range(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &CarvedRangeRequest {
                    artifact_id: artifact.artifact_id.clone(),
                    offset: 0,
                    length: 65536,
                },
            )
            .unwrap();
            assert_eq!(preview.bytes, image);
            assert!(preview.eof);
            let destination = case.temp.path().join("candidate.png");
            let export = CarvedExportRequest {
                artifact_id: artifact.artifact_id.clone(),
                destination_path: destination.to_string_lossy().into_owned(),
            };
            let exported = export_carved_artifact(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &export,
            )
            .unwrap();
            assert_eq!(exported.bytes_written, image.len() as u64);
            assert_eq!(exported.sha256, artifact.sha256);
            assert_eq!(std::fs::read(&destination).unwrap(), image);
            assert!(export_carved_artifact(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &export,
            )
            .is_err());
            assert!(export_carved_artifact(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &CarvedExportRequest {
                    artifact_id: artifact.artifact_id.clone(),
                    destination_path: path.to_string_lossy().into_owned(),
                },
            )
            .is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            Ok(())
        })
        .unwrap();
}

#[test]
fn raw_and_e01_tasks_yield_identical_png_ranges_and_digests() {
    let case = fixture::EvidenceCase::new();
    let image = png();
    let mut bytes = vec![0; 32768];
    bytes[4093..4093 + image.len()].copy_from_slice(&image);
    let raw = case.temp.path().join("source.raw");
    std::fs::write(&raw, &bytes).unwrap();
    let e01 = case.temp.path().join("source.E01");
    ntfs_fixture::write_e01(&e01, &bytes).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "raw", &raw, DataSourceKind::Raw));
            drop(case.source(connection, "e01", &e01, DataSourceKind::E01));
            let raw_result = {
                let carving_request = request(connection, &case, "raw");
                execute(
                    connection,
                    &case,
                    carving_request,
                    false,
                    &AtomicBool::new(false),
                )
            }
            .unwrap();
            let e01_result = {
                let carving_request = request(connection, &case, "e01");
                execute(
                    connection,
                    &case,
                    carving_request,
                    false,
                    &AtomicBool::new(false),
                )
            }
            .unwrap();
            assert_eq!((raw_result.complete, e01_result.complete), (1, 1));
            let raw_artifact = &raw_result.artifacts[0];
            let e01_artifact = &e01_result.artifacts[0];
            assert_eq!(raw_artifact.offset, e01_artifact.offset);
            assert_eq!(raw_artifact.length, e01_artifact.length);
            assert_eq!(raw_artifact.sha256, e01_artifact.sha256);
            assert_ne!(raw_artifact.artifact_id, e01_artifact.artifact_id);
            Ok(())
        })
        .unwrap();
}

#[test]
fn cancellation_and_invalid_addresses_never_publish_completed_tasks() {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, png()).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "source", &path, DataSourceKind::Raw));
            let cancelled = {
                let carving_request = request(connection, &case, "source");
                execute(
                    connection,
                    &case,
                    carving_request,
                    false,
                    &AtomicBool::new(true),
                )
            }
            .unwrap_err();
            assert_eq!(cancelled.category(), ErrorCategory::Cancelled);
            let mut invalid = request(connection, &case, "source");
            invalid.offset = Some(9_007_199_254_740_993);
            assert!(execute(connection, &case, invalid, false, &AtomicBool::new(false)).is_err());
            let completed: u64 =
                persistence_sqlite::test_fixtures::completed_evidence_task_count(connection)?;
            assert_eq!(completed, 0);
            let result = {
                let carving_request = request(connection, &case, "source");
                execute(
                    connection,
                    &case,
                    carving_request,
                    false,
                    &AtomicBool::new(false),
                )
            }
            .unwrap();
            std::fs::write(&path, vec![0; 512]).unwrap();
            assert!(read_carved_artifact_range(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &CarvedRangeRequest {
                    artifact_id: result.artifacts[0].artifact_id.clone(),
                    offset: 0,
                    length: 16,
                },
            )
            .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn prepared_carving_rejects_another_source_before_writing_artifacts() {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, png()).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            drop(case.source(connection, "source-a", &path, DataSourceKind::Raw));
            drop(case.source(connection, "source-b", &path, DataSourceKind::Raw));
            let plan = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                EvidenceTaskRequest::CarvePng(request(connection, &case, "source-a")),
                None,
            )
            .unwrap();
            let error = evidence_tasks::execute_carving(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &request(connection, &case, "source-b"),
                &plan.input,
                &AtomicBool::new(false),
                &|_, _| {},
            )
            .unwrap_err();
            assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
            for source in ["source-a", "source-b"] {
                let connection = persistence_source::SourceReadSession::open_registered(
                    connection,
                    &case.active.case_root,
                    &DataSourceId(source.into()),
                )
                .unwrap();
                assert_eq!(ArtifactRepo::new(&connection).count().unwrap(), 0);
            }
            Ok(())
        })
        .unwrap();
}
