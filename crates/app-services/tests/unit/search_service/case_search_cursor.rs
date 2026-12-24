use super::{
    decode_cursor, encode_cursor, identity_digest, request_blake3, validate_cursor,
    validate_window, SearchCursorPayload, SearchSourceCursor, SourceIdentity, CURSOR_KIND,
};

#[test]
fn cursor_window_can_exceed_the_legacy_offset_limit() {
    let total = 1_421_594;

    validate_window(None, total, total, 100_000)
        .expect("cursor pagination must remain valid beyond the legacy offset window");
}

fn request() -> domain::file_search::SearchFilesRequest {
    domain::file_search::SearchFilesRequest {
        query: String::new(),
        match_path: false,
        entry_type: Default::default(),
        extensions: Vec::new(),
        data_source_ids: Vec::new(),
        sort_key: Default::default(),
        sort_direction: Default::default(),
        offset: 0,
        limit: 50,
        cursor: None,
    }
}

#[test]
fn source_digest_covers_every_version_field_and_the_stable_source_order() {
    let identity = SourceIdentity {
        case_id: "case",
        source_id: "source",
        revision: 9_007_199_254_740_993,
        catalog_generation: "catalog",
        index_generation: "index",
        schema_version: 5,
        snapshot_opstamp: 123,
    };
    let expected = identity_digest(&[identity]).unwrap();
    for changed in [
        SourceIdentity {
            case_id: "another-case",
            ..identity
        },
        SourceIdentity {
            source_id: "another-source",
            ..identity
        },
        SourceIdentity {
            revision: identity.revision + 1,
            ..identity
        },
        SourceIdentity {
            catalog_generation: "another-catalog",
            ..identity
        },
        SourceIdentity {
            index_generation: "another-index",
            ..identity
        },
        SourceIdentity {
            schema_version: 6,
            ..identity
        },
        SourceIdentity {
            snapshot_opstamp: 124,
            ..identity
        },
    ] {
        assert_ne!(expected, identity_digest(&[changed]).unwrap());
    }
    let another = SourceIdentity {
        source_id: "another-source",
        ..identity
    };
    assert_ne!(
        identity_digest(&[identity, another]).unwrap(),
        identity_digest(&[another, identity]).unwrap(),
    );
}

#[test]
fn complete_128_source_identity_sets_fit_the_existing_cursor_size_limit() {
    let case_id = domain::CaseId("case-".to_owned() + &"c".repeat(200));
    let source_ids = (0..128)
        .map(|index| format!("source-{index:03}-{}", "s".repeat(200)))
        .collect::<Vec<_>>();
    let catalog = "immutable-catalog-".to_owned() + &"g".repeat(500);
    let index = "i".repeat(64);
    let identities = source_ids
        .iter()
        .map(|source_id| SourceIdentity {
            case_id: &case_id.0,
            source_id,
            revision: 9_007_199_254_740_993,
            catalog_generation: &catalog,
            index_generation: &index,
            schema_version: 5,
            snapshot_opstamp: u64::MAX,
        })
        .collect::<Vec<_>>();
    let request = request();
    let payload = SearchCursorPayload {
        kind: CURSOR_KIND.into(),
        case_id: case_id.0.clone(),
        request_blake3: request_blake3(&request),
        sources_blake3: identity_digest(&identities).unwrap(),
        consumed: 128,
        total: 256,
        available: 256,
        sources: (0..128)
            .map(|index| SearchSourceCursor {
                total_count: 2,
                after: Some((
                    format!("report-{index:03}.txt"),
                    format!("mft:2:{index:06}"),
                )),
            })
            .collect(),
    };
    let cursor = encode_cursor(payload).unwrap();
    assert!(cursor.len() < infrastructure::paging::MAX_OPAQUE_CURSOR_LENGTH);
    let decoded = validate_cursor(decode_cursor(&cursor).unwrap(), &case_id, &request).unwrap();
    assert_eq!(decoded.sources.len(), 128);
    assert_eq!(
        decoded.sources_blake3,
        identity_digest(&identities).unwrap()
    );
    assert_eq!(
        decoded.sources[127].after.as_ref().unwrap().1,
        "mft:2:000127"
    );
    let mut too_many = decoded;
    too_many.sources.push(SearchSourceCursor {
        total_count: 0,
        after: None,
    });
    assert!(validate_cursor(too_many, &case_id, &request).is_err());
    let mut old = decode_cursor(&cursor).unwrap();
    old.kind = "case-file-search-v5".into();
    assert!(validate_cursor(old, &case_id, &request).is_err());

    let mut changed = request;
    changed.query = "changed".into();
    assert!(validate_cursor(decode_cursor(&cursor).unwrap(), &case_id, &changed).is_err());
}
