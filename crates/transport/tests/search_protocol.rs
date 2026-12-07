use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    file_search::{SearchCoverage, SearchFileHit, SearchFileResultPage},
    structure::SourceRevisionRef,
    FileEntryId,
};
use prost::Message;
use transport::proto::meow::search::v1 as wire;

#[test]
fn binary_search_results_preserve_u64_optional_zero_and_the_full_file_reference() {
    let reference = EvidenceRef::file(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 9_007_199_254_740_993,
            },
            "immutable-catalog",
        )
        .unwrap(),
        FileEntryId("42".into()),
    )
    .unwrap();
    let page = SearchFileResultPage {
        total: u64::MAX,
        available: u64::MAX,
        truncated: false,
        took_ms: 1,
        items: vec![SearchFileHit {
            file_id: "ds:source:42".into(),
            data_source_id: "source".into(),
            data_source_name: "Source".into(),
            name: "file".into(),
            path: "/file".into(),
            entry_type: "file".into(),
            extension: None,
            size: Some(0),
            modified_at: None,
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            match_source: "filename".into(),
            matched_sources: vec!["filename".into()],
            snippet: None,
            evidence_ref: reference.clone(),
        }],
        coverage: SearchCoverage {
            expected_entry_count: u64::MAX,
            indexed_entry_count: u64::MAX,
            complete: true,
            ..Default::default()
        },
        next_cursor: None,
    };
    let response =
        wire::SearchFilesResponse::decode(transport::search::response(Ok(page)).as_slice())
            .unwrap();
    let Some(wire::search_files_response::Result::Value(page)) = response.result else {
        panic!("search result is required");
    };
    assert_eq!(page.total, u64::MAX);
    assert_eq!(page.items[0].size, Some(0));
    assert_eq!(page.items[0].extension, None);
    assert_eq!(
        transport::evidence_reference::from_proto(page.items[0].evidence_ref.as_ref().unwrap())
            .unwrap(),
        reference
    );
    let json =
        transport::proto_json::to_value("meow.search.v1.SearchFileResultPage", &page).unwrap();
    assert_eq!(json["total"], u64::MAX.to_string());
    assert_eq!(
        json["items"][0]["evidenceRef"]["file"]["generation"]["sourceRevision"]["revision"],
        "9007199254740993"
    );
}

#[test]
fn search_requests_reject_unknown_enums_and_explicit_zero_limits() {
    let request = wire::SearchFilesRequest {
        entry_type: i32::MAX,
        ..Default::default()
    };
    assert!(transport::search::request(request).is_err());
    assert!(transport::search::request(wire::SearchFilesRequest {
        limit: Some(0),
        ..Default::default()
    })
    .is_err());
    let request = transport::search::request(wire::SearchFilesRequest::default()).unwrap();
    assert_eq!(request.limit, 50);
    assert_eq!(request.offset, 0);
}
