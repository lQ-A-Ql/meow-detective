#[path = "support/catalog_consistency.rs"]
mod fixture;
#[path = "../../persistence-source/tests/support/catalog_successor.rs"]
mod successor;

use domain::error::ServiceErrorCategory;
use domain::evidence_lineage::EvidenceRef;
use domain::file_catalog::{FileSortDirection, FileSortKey};
use evidence_access::file_service::FileServiceError;
use fixture::{global, page_json, request, Fixture, OTHER, SOURCE};
use mcp_adapter::McpHostServiceError;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::{DataSourceRepo, SourceRevisionRepo};
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[test]
fn desktop_and_mcp_share_rows_references_counts_and_current_digests() {
    let fixture = Fixture::new();
    let expected = fixture.calculate_digest();
    assert_eq!(
        expected,
        infrastructure::hashing::digest_bytes(
            fixture::BYTES,
            infrastructure::hashing::HashAlgorithm::Sha256
        )
    );
    let reader = fixture.reader();
    let parent = global(SOURCE, "directory");
    let mut query = request(Some(&parent));
    query.limit = 100;
    let directory_ref = fixture.file_ref(&reader, &parent);
    let desktop = fixture.desktop(&reader, &directory_ref, &query).unwrap();
    let mcp = fixture.mcp(&reader, SOURCE, &query).unwrap();
    assert_eq!(page_json(desktop.clone()), page_json(mcp));
    assert_eq!(desktop.total_count, 5);
    assert!(!desktop.truncated);
    let row = desktop
        .rows
        .iter()
        .find(|row| row.id == global(SOURCE, "file"))
        .unwrap();
    assert_eq!(row.hash_sha256.as_deref(), Some(expected.as_str()));
    assert_eq!(row.evidence_ref.source().unwrap().source_id, SOURCE);
    assert_eq!(row.parent_id.as_deref(), Some(parent.as_str()));
    let writer = fixture.writer();
    let (_, mut content) = SourceRevisionRepo::new(&writer)
        .current(&fixture.case.active.meta.id.0, SOURCE)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId::new("changed-capture").unwrap();
    SourceRevisionRepo::new(&writer)
        .bind(&fixture.case.active.meta.id.0, SOURCE, &content, true)
        .unwrap();
    assert!(matches!(
        fixture.desktop(&reader, &directory_ref, &query),
        Err(FileServiceError::Binding(
            source_kernel::source_runtime::BindingError::Changed
        ))
    ));
    let current_ref = fixture.file_ref(&reader, &parent);
    let current = fixture.desktop(&reader, &current_ref, &query).unwrap();
    assert!(current
        .rows
        .iter()
        .find(|row| row.id == global(SOURCE, "file"))
        .unwrap()
        .hash_sha256
        .is_none());
    assert_eq!(
        page_json(current),
        page_json(fixture.mcp(&reader, SOURCE, &query).unwrap())
    );
}

#[test]
fn explicit_source_roots_and_desktop_required_selection_remain_distinct() {
    let fixture = Fixture::new();
    let reader = fixture.reader();
    let query = request(None);
    let empty = transport::catalog::rows_request(
        transport::proto::meow::evidence::v1::GetFileRowsRequest::default(),
    )
    .unwrap_err();
    assert_eq!(empty.message, "directoryRef is required");
    let root = fixture.mcp(&reader, SOURCE, &query).unwrap();
    assert_eq!(root.total_count, 1);
    assert_eq!(root.rows[0].id, global(SOURCE, "directory"));
    assert_ne!(root.rows[0].id, global(OTHER, "directory"));
    let other = fixture.mcp(&reader, OTHER, &query).unwrap();
    assert_eq!(other.rows[0].id, global(OTHER, "directory"));
}

#[test]
fn desktop_keeps_sort_and_visibility_while_mcp_keeps_protocol_defaults() {
    let fixture = Fixture::new();
    let reader = fixture.reader();
    let source = fixture.source();
    let parent = global(SOURCE, "directory");
    let defaults = request(Some(&parent));
    let directory_ref = fixture.file_ref(&reader, &parent);
    let expected_mcp = page_json(fixture.desktop(&reader, &directory_ref, &defaults).unwrap());
    for key in [
        FileSortKey::Name,
        FileSortKey::Size,
        FileSortKey::ModifiedAt,
        FileSortKey::Ext,
    ] {
        for direction in [FileSortDirection::Asc, FileSortDirection::Desc] {
            for show_hidden in [false, true] {
                let mut query = defaults.clone();
                query.sort_key = key;
                query.sort_direction = direction;
                query.show_hidden = show_hidden;
                let page = fixture.desktop(&reader, &directory_ref, &query).unwrap();
                let mut oracle = FileRepo::new(&source)
                    .find_children(&domain::FileEntryId("directory".into()))
                    .unwrap();
                oracle.retain(|entry| show_hidden || (!entry.hidden && !entry.system));
                let sort = match key {
                    FileSortKey::Name => persistence_source::repositories::FileSortKey::Name,
                    FileSortKey::Size => persistence_source::repositories::FileSortKey::Size,
                    FileSortKey::ModifiedAt => {
                        persistence_source::repositories::FileSortKey::ModifiedAt
                    }
                    FileSortKey::Ext => persistence_source::repositories::FileSortKey::Ext,
                };
                let order = match direction {
                    FileSortDirection::Asc => {
                        persistence_source::repositories::FileSortDirection::Asc
                    }
                    FileSortDirection::Desc => {
                        persistence_source::repositories::FileSortDirection::Desc
                    }
                };
                persistence_source::repositories::sort_entries(&mut oracle, sort, order, false)
                    .unwrap();
                assert_eq!(page.total_count, oracle.len() as u64);
                assert_eq!(
                    page.rows
                        .iter()
                        .map(|row| row.id.clone())
                        .collect::<Vec<_>>(),
                    oracle
                        .iter()
                        .take(query.limit as usize)
                        .map(|entry| global(SOURCE, &entry.id.0))
                        .collect::<Vec<_>>()
                );
                assert_eq!(page.truncated, (query.limit as u64) < page.total_count);
                assert_eq!(
                    page_json(fixture.mcp(&reader, SOURCE, &query).unwrap()),
                    expected_mcp
                );
            }
        }
    }
}

#[test]
fn both_entry_points_reject_missing_and_non_directory_parents() {
    let fixture = Fixture::new();
    let reader = fixture.reader();
    let directory = fixture.file_ref(&reader, &global(SOURCE, "directory"));
    for (local, missing) in [("missing", true), ("file", false)] {
        let query = request(Some(&global(SOURCE, local)));
        let reference = if missing {
            EvidenceRef::file(
                directory.generation().unwrap().clone(),
                domain::FileEntryId(local.into()),
            )
            .unwrap()
        } else {
            fixture.file_ref(&reader, &global(SOURCE, local))
        };
        let desktop = fixture.desktop(&reader, &reference, &query).unwrap_err();
        let McpHostServiceError::File(mcp) = fixture.mcp(&reader, SOURCE, &query).unwrap_err()
        else {
            panic!("expected shared file error")
        };
        assert_eq!(desktop.category(), mcp.category());
        assert_eq!(desktop.code(), mcp.code());
        assert_eq!(desktop.to_string(), mcp.to_string());
        if missing {
            assert!(
                matches!(desktop, FileServiceError::NotFound(_)),
                "{desktop:?}"
            );
            assert!(mcp.to_string().contains("refresh"));
        } else {
            assert!(
                matches!(desktop, FileServiceError::InvalidInput(_)),
                "{desktop:?}"
            );
        }
    }
}

#[test]
fn source_ownership_ranges_and_not_ready_remain_checked() {
    let fixture = Fixture::new();
    let reader = fixture.reader();
    let foreign = request(Some(&global(OTHER, "directory")));
    assert!(matches!(
        fixture.mcp(&reader, SOURCE, &foreign),
        Err(McpHostServiceError::File(FileServiceError::Security(_)))
    ));
    let parent = global(SOURCE, "directory");
    let directory_ref = fixture.file_ref(&reader, &parent);
    let mut invalid = request(Some(&parent));
    invalid.offset = u64::MAX;
    assert!(matches!(
        fixture.desktop(&reader, &directory_ref, &invalid),
        Err(FileServiceError::InvalidInput(_))
    ));
    assert!(matches!(
        fixture.mcp(&reader, SOURCE, &invalid),
        Err(McpHostServiceError::File(FileServiceError::InvalidInput(_)))
    ));
    invalid.offset = 0;
    invalid.limit = 201;
    assert!(matches!(
        fixture.mcp(&reader, SOURCE, &invalid),
        Err(McpHostServiceError::InvalidInput)
    ));
    DataSourceRepo::new(&fixture.writer())
        .update_import_state(&domain::DataSourceId(SOURCE.into()), "failed", None)
        .unwrap();
    let query = request(Some(&global(SOURCE, "directory")));
    let desktop = fixture
        .desktop(&reader, &directory_ref, &query)
        .unwrap_err();
    let McpHostServiceError::File(mcp) = fixture.mcp(&reader, SOURCE, &query).unwrap_err() else {
        panic!("expected shared readiness error")
    };
    assert_eq!(desktop.category(), mcp.category());
    assert_eq!(desktop.code(), mcp.code());
    assert_eq!(desktop.to_string(), mcp.to_string());
    assert!(fixture.mcp(&reader, OTHER, &request(None)).is_ok());
}

#[test]
fn both_queries_reject_catalog_change_before_digest_assembly_finishes() {
    for mcp in [false, true] {
        let fixture = Fixture::new();
        fixture.calculate_digest();
        let mut reader = fixture.reader();
        let directory_ref = fixture.file_ref(&reader, &global(SOURCE, "directory"));
        let root = fixture.case.active.case_root.clone();
        let replacement_path = fixture
            .case
            .temp
            .path()
            .join(SOURCE)
            .join("folder/replaced.txt");
        std::fs::write(&replacement_path, fixture::BYTES).unwrap();
        let case_path = fixture.case.active.db_path();
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        persistence_sqlite::test_fixtures::on_next_evidence_digest_read(&mut reader, move || {
            observed.fetch_add(1, Ordering::SeqCst);
            let writer = persistence_sqlite::CaseWriteSession::open_existing(&case_path).unwrap();
            let source = persistence_source::SourceWriteSession::open_registered(
                &writer,
                &root,
                &domain::DataSourceId(SOURCE.into()),
            )
            .unwrap();
            let mut replacement = FileRepo::new(&source)
                .find_by_id(&domain::FileEntryId("file".into()))
                .unwrap()
                .unwrap();
            replacement.path = "folder/replaced.txt".into();
            replacement.name = "replaced.txt".into();
            successor::replace_file(&source, &replacement);
        })
        .unwrap();
        let mut query = request(Some(&global(SOURCE, "directory")));
        query.limit = 100;
        let result = if mcp {
            fixture
                .mcp(&reader, SOURCE, &query)
                .map(|_| ())
                .map_err(|error| format!("{error:?}"))
        } else {
            fixture
                .desktop(&reader, &directory_ref, &query)
                .map(|_| ())
                .map_err(|error| format!("{error:?}"))
        };
        assert!(result.is_err(), "query accepted changed revision");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{result:?}");
    }
}

#[test]
fn data_source_queries_share_application_results_and_keep_summary_redaction() {
    let fixture = Fixture::new();
    let reader = fixture.reader();
    let sources = app_services::evidence::sources(
        &reader,
        &fixture.case.active.case_root,
        &fixture.case.active.meta.id,
    )
    .unwrap();
    let list = mcp_adapter::execute_tool(
        fixture.context(&reader),
        "forensics.list_data_sources",
        &json!({}),
    )
    .unwrap();
    assert_eq!(list.as_array().unwrap().len(), sources.len());
    for source in sources {
        let summary = list
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == source.id)
            .unwrap();
        assert_eq!(summary["name"], source.name);
        assert_eq!(
            summary["importState"].as_str(),
            source.import_state.as_deref()
        );
        assert!(summary.get("sourcePath").is_none());
        assert!(!summary
            .to_string()
            .contains(fixture.case.temp.path().to_str().unwrap()));
        let detail = mcp_adapter::execute_tool(
            fixture.context(&reader),
            "forensics.get_data_source",
            &json!({"dataSourceId":source.id}),
        )
        .unwrap();
        assert_eq!(&detail, summary);
    }
    assert!(matches!(
        mcp_adapter::execute_tool(
            fixture.context(&reader),
            "forensics.get_data_source",
            &json!({"dataSourceId":"another-case-source"})
        ),
        Err(McpHostServiceError::NotFoundDetail(_))
    ));
}
#[test]
fn both_queries_reject_a_revision_replaced_after_the_page_is_read() {
    for mcp in [false, true] {
        let fixture = Fixture::new();
        let mut reader = fixture.reader();
        let directory_ref = fixture.file_ref(&reader, &global(SOURCE, "directory"));
        let writer = fixture.writer();
        let case_id = fixture.case.active.meta.id.0.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        persistence_sqlite::test_fixtures::on_next_evidence_digest_read(&mut reader, move || {
            observed.fetch_add(1, Ordering::SeqCst);
            let revisions = SourceRevisionRepo::new(&writer);
            let (_, mut content) = revisions.current(&case_id, SOURCE).unwrap();
            content.acquisition_id =
                domain::structure::AcquisitionId::new("replaced-at-entry").unwrap();
            revisions.bind(&case_id, SOURCE, &content, true).unwrap();
        })
        .unwrap();
        let query = request(Some(&global(SOURCE, "directory")));
        let result = if mcp {
            fixture
                .mcp(&reader, SOURCE, &query)
                .map(|_| ())
                .map_err(|error| format!("{error:?}"))
        } else {
            fixture
                .desktop(&reader, &directory_ref, &query)
                .map(|_| ())
                .map_err(|error| format!("{error:?}"))
        };
        assert!(result.is_err(), "query accepted changed revision");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{result:?}");
    }
}
