#[path = "../../persistence-source/tests/support/catalog_successor.rs"]
mod successor;

#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::{
    CaseFileExtractionRequest, EvidenceService, FileExtractionDestinationScope,
};
use domain::error::ServiceErrorCategory;
use domain::{
    evidence_io::FileRangeRequest, evidence_lineage::EvidenceRef, DataSourceId, DataSourceKind,
};
use evidence_access::file_service;
use std::sync::Arc;

fn service() -> (EvidenceService, Arc<file_service::PreviewRuntimeRegistry>) {
    let registry = Arc::new(file_service::PreviewRuntimeRegistry::default());
    (
        EvidenceService::new(
            registry.clone(),
            Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
        ),
        registry,
    )
}

#[test]
fn catalog_reference_opens_and_extracts_the_browsed_file() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("first.txt"), b"first version").unwrap();
    let connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &*connection,
        "source",
        &directory,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "file", "first.txt", 13);
    let page = file_service::list_file_entries_page_for_case(
        &*connection,
        &case.active.case_root,
        &case.active.meta.id,
        &DataSourceId("source".into()),
        None,
        0,
        10,
    )
    .unwrap();
    assert_eq!(page.total_count, 1);
    let reference = &page.rows[0].evidence_ref;
    assert_eq!(reference.local_id(), Some("file"));
    let (service, registry) = service();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            reference,
            None,
        )
        .unwrap();
    let range = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 0,
                length: 13,
            },
        )
        .unwrap();
    assert_eq!(range.range.raw_bytes, b"first version");
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    let destination = case.temp.path().join("export.txt");
    let extracted = service
        .extract(
            CaseFileExtractionRequest {
                case_conn: &*connection,
                case_root: &case.active.case_root,
                case_id: &case.active.meta.id,
                file_ref: reference,
                destination_path: &destination,
                overwrite: false,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(std::fs::read(destination).unwrap(), b"first version");
    assert_eq!(extracted.bytes_written, 13);
    assert!(extracted.size_verified);
    assert_eq!(registry.stats().unwrap().session_count, 0);
}

#[test]
fn identical_local_ids_in_two_sources_read_and_extract_their_own_real_bytes() {
    let case = fixture::EvidenceCase::new();
    let connection = case.active.write_session().unwrap();
    let (service, registry) = service();
    let mut references = Vec::new();
    for (source_id, expected) in [("source-a", b"evidence-a"), ("source-b", b"evidence-b")] {
        let directory = case.temp.path().join(source_id);
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("report.txt"), expected).unwrap();
        let source = case.building_source(
            &*connection,
            source_id,
            &directory,
            DataSourceKind::LogicalDirectory,
        );
        fixture::entry(
            &source,
            source_id,
            "42",
            "report.txt",
            expected.len() as u64,
        );
        let page = file_service::list_file_entries_page_for_case(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &DataSourceId(source_id.into()),
            None,
            0,
            10,
        )
        .unwrap();
        assert_eq!(page.total_count, 1);
        assert_eq!(page.rows.len(), 1);
        let reference = &page.rows[0].evidence_ref;
        assert_eq!(reference.local_id(), Some("42"));
        assert_eq!(reference.source().unwrap().source_id, source_id);
        let opened = service
            .open(
                &*connection,
                &case.active.case_root,
                &case.active.meta.id,
                reference,
                None,
            )
            .unwrap();
        let range = service
            .read(
                &case.active.meta.id,
                &FileRangeRequest {
                    handle_id: opened.info.handle_id.clone(),
                    offset: 0,
                    length: expected.len() as u32,
                },
            )
            .unwrap();
        assert_eq!(&range.source_revision, reference.source().unwrap());
        assert_eq!(range.range.raw_bytes, expected);
        assert!(service
            .close(&case.active.meta.id, &opened.info.handle_id)
            .unwrap());
        let destination = case.temp.path().join(format!("{source_id}-export.txt"));
        let extracted = service
            .extract(
                CaseFileExtractionRequest {
                    case_conn: &*connection,
                    case_root: &case.active.case_root,
                    case_id: &case.active.meta.id,
                    file_ref: reference,
                    destination_path: &destination,
                    overwrite: false,
                    destination_scope: FileExtractionDestinationScope::External,
                },
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(extracted.bytes_written, expected.len() as u64);
        assert_eq!(std::fs::read(destination).unwrap(), expected);
        assert_eq!(
            std::fs::read(directory.join("report.txt")).unwrap(),
            expected
        );
        references.push(reference.clone());
    }
    assert_ne!(references[0], references[1]);
    assert_eq!(registry.stats().unwrap().session_count, 0);
}

#[test]
fn replaced_source_revision_rejects_old_open_and_extraction_until_catalog_refresh() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("report.txt");
    std::fs::write(&path, b"first version").unwrap();
    let connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &*connection,
        "source",
        &directory,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "42", "report.txt", 13);
    let old = case.file_reference(&*connection, "ds:source:42");
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&*connection);
    let (prior_revision, mut content) =
        revisions.current(&case.active.meta.id.0, "source").unwrap();
    assert_eq!(old.source(), Some(&prior_revision));
    std::fs::write(&path, b"newer version").unwrap();
    content.acquisition_id =
        domain::structure::AcquisitionId::new("replacement-acquisition").unwrap();
    let replaced = revisions
        .bind(&case.active.meta.id.0, "source", &content, true)
        .unwrap();
    assert_eq!(replaced.revision, prior_revision.revision + 1);
    let (service, registry) = service();
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &old,
            None,
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    assert_eq!(registry.stats().unwrap().session_count, 0);
    let rejected = case.temp.path().join("rejected.txt");
    let error = service
        .extract(
            CaseFileExtractionRequest {
                case_conn: &*connection,
                case_root: &case.active.case_root,
                case_id: &case.active.meta.id,
                file_ref: &old,
                destination_path: &rejected,
                overwrite: false,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    assert!(!rejected.exists());
    let current = case.file_reference(&*connection, "ds:source:42");
    assert_eq!(current.source(), Some(&replaced));
    assert_eq!(
        current.generation().unwrap().generation(),
        old.generation().unwrap().generation()
    );
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &current,
            None,
        )
        .unwrap();
    let range = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 0,
                length: 13,
            },
        )
        .unwrap();
    assert_eq!(range.source_revision, replaced);
    assert_eq!(range.range.raw_bytes, b"newer version");
    assert!(service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap());
    let destination = case.temp.path().join("current.txt");
    let extracted = service
        .extract(
            CaseFileExtractionRequest {
                case_conn: &*connection,
                case_root: &case.active.case_root,
                case_id: &case.active.meta.id,
                file_ref: &current,
                destination_path: &destination,
                overwrite: false,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(extracted.bytes_written, 13);
    assert_eq!(std::fs::read(destination).unwrap(), b"newer version");
    assert_eq!(registry.stats().unwrap().session_count, 0);
}

#[test]
fn changed_catalog_with_equal_counts_rejects_old_open_and_extraction() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("first.txt"), b"first version").unwrap();
    std::fs::write(directory.join("second.txt"), b"newer version").unwrap();
    let connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &*connection,
        "source",
        &directory,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "file", "first.txt", 13);
    let old = case.file_reference(&*connection, "ds:source:file");
    let old_revision = old.source().unwrap().clone();
    let count = persistence_source::repositories::FileRepo::new(&source)
        .count_all()
        .unwrap();
    let mut replacement = persistence_source::repositories::FileRepo::new(&source)
        .find_by_id(&domain::FileEntryId("file".into()))
        .unwrap()
        .unwrap();
    replacement.path = "second.txt".into();
    replacement.name = "second.txt".into();
    successor::replace_file(&source, &replacement);
    assert_eq!(
        persistence_source::repositories::FileRepo::new(&source)
            .count_all()
            .unwrap(),
        count
    );
    let current = case.file_reference(&*connection, "ds:source:file");
    assert_eq!(current.source(), Some(&old_revision));
    assert_ne!(old.generation(), current.generation());
    let (service, registry) = service();
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &old,
            None,
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    assert_eq!(registry.stats().unwrap().session_count, 0);
    let destination = case.temp.path().join("rejected.txt");
    let error = service
        .extract(
            CaseFileExtractionRequest {
                case_conn: &*connection,
                case_root: &case.active.case_root,
                case_id: &case.active.meta.id,
                file_ref: &old,
                destination_path: &destination,
                overwrite: false,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut |_| {},
        )
        .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
    assert!(!destination.exists());
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &current,
            None,
        )
        .unwrap();
    assert_eq!(
        service
            .read(
                &case.active.meta.id,
                &FileRangeRequest {
                    handle_id: opened.info.handle_id.clone(),
                    offset: 0,
                    length: 13,
                }
            )
            .unwrap()
            .range
            .raw_bytes,
        b"newer version"
    );
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
}

#[test]
fn file_open_rejects_another_case_and_a_non_file_reference() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("note.txt"), b"evidence").unwrap();
    let connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &*connection,
        "source",
        &directory,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "file", "note.txt", 8);
    let reference = case.file_reference(&*connection, "ds:source:file");
    let (service, registry) = service();
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &domain::CaseId("another-case".into()),
            &reference,
            None,
        )
        .unwrap_err();
    assert!(matches!(error, file_service::FileServiceError::Security(_)));
    let source_reference =
        EvidenceRef::source_revision(reference.source().unwrap().clone()).unwrap();
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &source_reference,
            None,
        )
        .unwrap_err();
    assert!(matches!(
        error,
        file_service::FileServiceError::InvalidInput(_)
    ));
    assert_eq!(registry.stats().unwrap().session_count, 0);
}

#[test]
fn directory_pages_reject_a_catalog_replacement_with_equal_counts() {
    use domain::file_catalog::{FileChildrenRequest, FileDirectoryRowsRequest, FileRowsRequest};
    use domain::{EntryType, FileEntryId};
    use persistence_source::repositories::FileRepo;

    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    let connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &*connection,
        "source",
        &directory,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry_with_metadata(
        &source,
        "source",
        "root",
        "/",
        0,
        EntryType::Directory,
        None,
    );
    let files = FileRepo::new(&source);
    let root = files
        .find_by_id(&FileEntryId("root".into()))
        .unwrap()
        .unwrap();
    let first = domain::FileEntry {
        id: FileEntryId("first".into()),
        parent_id: Some(root.id.clone()),
        path: "first".into(),
        name: "first".into(),
        ..root.clone()
    };
    let mut second = domain::FileEntry {
        id: FileEntryId("second".into()),
        path: "second".into(),
        name: "second".into(),
        ..first.clone()
    };
    files.insert_batch(&[first, second.clone()]).unwrap();
    fixture::publish_source(&source, "source");
    let root_ref = || {
        file_service::get_file_tree_for_case(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            false,
        )
        .unwrap()
        .into_iter()
        .find(|node| node.id == "ds:source:root")
        .unwrap()
        .evidence_ref
    };
    let rows = |directory_ref: &EvidenceRef, offset| {
        file_service::get_file_rows_for_directory_ref(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &FileDirectoryRowsRequest {
                directory_ref: directory_ref.clone(),
                options: FileRowsRequest {
                    offset,
                    limit: 1,
                    ..Default::default()
                },
            },
        )
    };
    let children = |directory_ref: &EvidenceRef, offset| {
        file_service::get_file_children_for_directory_ref(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &FileChildrenRequest {
                directory_ref: directory_ref.clone(),
                offset,
                limit: 1,
                show_hidden: false,
            },
        )
    };
    let before = root_ref();
    let first_page = rows(&before, 0).unwrap();
    let second_page = rows(&before, 1).unwrap();
    assert_eq!(first_page.total_count, 2);
    assert_eq!(first_page.rows[0].name, "first");
    assert_eq!(second_page.rows[0].name, "second");
    assert_eq!(children(&before, 0).unwrap().children[0].name, "first");
    assert_eq!(children(&before, 1).unwrap().children[0].name, "second");

    second.path = "third".into();
    second.name = "third".into();
    successor::replace_file(&source, &second);
    let after = root_ref();
    assert_eq!(before.local_id(), after.local_id());
    assert_eq!(before.source(), after.source());
    assert_ne!(before.generation(), after.generation());
    assert_eq!(
        rows(&before, 1).unwrap_err().code(),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    assert_eq!(
        children(&before, 1).unwrap_err().code(),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    let page = rows(&after, 1).unwrap();
    assert_eq!(page.total_count, 2);
    assert_eq!(page.rows[0].name, "third");
    assert_eq!(children(&after, 1).unwrap().children[0].name, "third");
}
