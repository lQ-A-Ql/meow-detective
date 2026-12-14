use super::*;
use persistence_sqlite::repositories::evidence_lineage_repo::{
    SealedLineageCursor, SealedLineageFact, SealedLineagePage, SnapshotExecutionEvidence,
    VerifiedLineagePage,
};

fn page(fixture: &Fixture, index: u64, previous: Option<SealedLineageCursor>) -> SealedLineagePage {
    SealedLineagePage {
        binding_sha256: "a".repeat(64),
        index,
        previous,
        facts: vec![SealedLineageFact {
            version: fixture.fact(&format!("page-{index}"), Confidence::Candidate),
            relation: LineageRelationKind::ContentDependency,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            record: None,
        }],
    }
}

fn encoded(page: &SealedLineagePage) -> (Vec<u8>, SealedLineageCursor) {
    let bytes = serde_json::to_vec_pretty(page).unwrap();
    let cursor = SealedLineageCursor {
        index: page.index,
        page_sha256: hex::encode(Sha256::digest(&bytes)),
    };
    (bytes, cursor)
}

#[test]
fn verified_lineage_pages_bind_actual_storage_bytes_and_all_page_limits() {
    let fixture = Fixture::new();
    let original = page(&fixture, 0, None);
    let (bytes, cursor) = encoded(&original);
    let verified = VerifiedLineagePage::decode(
        &bytes,
        &cursor,
        &original.binding_sha256,
        1,
        1,
        bytes.len() as u64,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap();
    assert_eq!(verified.cursor(), &cursor);
    assert_eq!(verified.page().facts[0].version, original.facts[0].version);
    assert_ne!(
        hex::encode(Sha256::digest(serde_json::to_vec(&original).unwrap())),
        cursor.page_sha256,
    );
    for corruption in [
        "bytes",
        "digest",
        "index",
        "binding",
        "rows",
        "length",
        "page-count",
    ] {
        let mut bytes = bytes.clone();
        let mut expected = cursor.clone();
        let mut binding = original.binding_sha256.clone();
        let mut count = 1;
        let mut rows = 1;
        let mut max_bytes = bytes.len() as u64;
        match corruption {
            "bytes" => bytes.push(b' '),
            "digest" => expected.page_sha256 = "b".repeat(64),
            "index" => expected.index = 1,
            "binding" => binding = "b".repeat(64),
            "rows" => rows = 0,
            "length" => max_bytes -= 1,
            "page-count" => count = 0,
            _ => unreachable!(),
        }
        assert!(
            VerifiedLineagePage::decode(
                &bytes,
                &expected,
                &binding,
                count,
                rows,
                max_bytes,
                std::num::NonZeroUsize::MIN
            )
            .is_err(),
            "{corruption}"
        );
    }
    let mut empty = original;
    empty.facts.clear();
    let (bytes, cursor) = encoded(&empty);
    assert!(VerifiedLineagePage::decode(
        &bytes,
        &cursor,
        &empty.binding_sha256,
        1,
        1,
        4096,
        std::num::NonZeroUsize::MIN
    )
    .is_err());
}

#[test]
fn parallel_page_decoding_preserves_order_and_rejects_changed_fact_identities() {
    let fixture = Fixture::new();
    let mut original = page(&fixture, 0, None);
    original.facts = (0..128)
        .map(|position| SealedLineageFact {
            version: fixture.fact(&format!("parallel-fact-{position}"), Confidence::Candidate),
            relation: LineageRelationKind::ContentDependency,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            record: None,
        })
        .collect();
    let (bytes, cursor) = encoded(&original);
    for workers in [1, 2, 8] {
        let actual = VerifiedLineagePage::decode(
            &bytes,
            &cursor,
            &original.binding_sha256,
            1,
            128,
            4 * 1024 * 1024,
            std::num::NonZeroUsize::new(workers).unwrap(),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_vec(actual.page()).unwrap(),
            serde_json::to_vec(&original).unwrap()
        );
        let mut corrupt = serde_json::to_value(&original).unwrap();
        corrupt["facts"][127]["version"]["contentSha256"] = json!("f".repeat(64));
        let invalid = serde_json::to_vec(&corrupt).unwrap();
        let changed = SealedLineageCursor {
            index: 0,
            page_sha256: hex::encode(Sha256::digest(&invalid)),
        };
        assert!(VerifiedLineagePage::decode(
            &invalid,
            &changed,
            &original.binding_sha256,
            1,
            128,
            4 * 1024 * 1024,
            std::num::NonZeroUsize::new(workers).unwrap()
        )
        .is_err());
    }
}

#[test]
fn verified_page_chain_advances_only_after_the_page_transaction_commits() {
    let fixture = Fixture::new();
    let first = page(&fixture, 0, None);
    let (first_bytes, first_cursor) = encoded(&first);
    let last = page(&fixture, 1, Some(first_cursor.clone()));
    let (last_bytes, last_cursor) = encoded(&last);
    let first = VerifiedLineagePage::decode(
        &first_bytes,
        &first_cursor,
        &"a".repeat(64),
        2,
        1,
        64 * 1024,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap();
    let last = VerifiedLineagePage::decode(
        &last_bytes,
        &last_cursor,
        &"a".repeat(64),
        2,
        1,
        64 * 1024,
        std::num::NonZeroUsize::MIN,
    )
    .unwrap();
    let owner = running(&fixture.connection, "verified-page-input");
    let (receipt, _) = metadata_receipt(
        &fixture,
        &owner,
        ActivitySubject::Source {
            capture: SourceCaptureRef::new(
                fixture.source.clone(),
                content(b"source").acquisition_id,
            )
            .unwrap(),
        },
    );
    let metadata: String = fixture
        .connection
        .query_row(
            "SELECT content_json FROM source_revisions WHERE source_id=?1 AND revision=?2",
            params![fixture.source.source_id, fixture.source.revision],
            |row| row.get(0),
        )
        .unwrap();
    let evidence = SnapshotExecutionEvidence::analysis(
        &receipt,
        "source-revision-metadata",
        &serde_json::from_str(&metadata).unwrap(),
    )
    .unwrap();
    let mut projection = evidence
        .seal_lineage_projection("a".repeat(64), Some(last_cursor))
        .unwrap();
    assert!(projection.page(&first).is_err());
    drop(projection.page(&last).unwrap());
    projection.page(&last).unwrap().committed();
    assert!(projection.page(&last).is_err());
    projection.page(&first).unwrap().committed();
    assert!(projection.page(&first).is_err());
}

#[test]
fn verified_lineage_pages_reject_missing_and_nonconsecutive_predecessors() {
    let fixture = Fixture::new();
    for (index, previous) in [
        (
            0,
            Some(SealedLineageCursor {
                index: 0,
                page_sha256: "b".repeat(64),
            }),
        ),
        (1, None),
        (
            2,
            Some(SealedLineageCursor {
                index: 0,
                page_sha256: "b".repeat(64),
            }),
        ),
    ] {
        let page = page(&fixture, index, previous);
        let (bytes, cursor) = encoded(&page);
        assert!(VerifiedLineagePage::decode(
            &bytes,
            &cursor,
            &page.binding_sha256,
            3,
            1,
            64 * 1024,
            std::num::NonZeroUsize::MIN,
        )
        .is_err());
    }
}
