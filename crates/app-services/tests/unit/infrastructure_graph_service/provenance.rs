use super::evidence;
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};

fn reference(source: &str, revision: u64, generation: &str) -> EvidenceRef {
    EvidenceRef::file(
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: source.into(),
                revision,
            },
            generation,
        )
        .unwrap(),
        FileEntryId("42".into()),
    )
    .unwrap()
}

#[test]
fn graph_provenance_keeps_source_revision_catalog_and_local_file_identity() {
    let expected = reference("source-a", 7, "catalog-a");
    let actual = evidence(
        "case",
        &serde_json::json!({
            "dataSourceId": "source-a",
            "evidenceRef": expected,
            "sourcePath": "/etc/hosts",
            "lineNumber": 3,
        }),
    )
    .unwrap();
    assert_eq!(actual[0].evidence_ref.as_ref(), Some(&expected));
    for other in [
        reference("source-b", 7, "catalog-a"),
        reference("source-a", 8, "catalog-a"),
        reference("source-a", 7, "catalog-b"),
    ] {
        let other = evidence("case", &serde_json::json!({ "evidenceRef": other })).unwrap();
        assert_ne!(actual[0].evidence_ref, other[0].evidence_ref);
    }
}

#[test]
fn a_local_file_id_without_a_complete_reference_provides_metadata_without_navigation() {
    let actual = evidence(
        "case",
        &serde_json::json!({
            "dataSourceId": "source",
            "fileId": "42",
            "sourceRevision": { "caseId": "case", "sourceId": "source", "revision": 1 },
        }),
    )
    .unwrap();
    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].data_source_id, "source");
    assert!(actual[0].evidence_ref.is_none());
}

#[test]
fn declared_references_from_another_case_or_source_are_rejected() {
    let reference = reference("source", 1, "catalog");
    assert!(evidence(
        "another-case",
        &serde_json::json!({ "evidenceRef": reference }),
    )
    .is_err());
    assert!(evidence(
        "case",
        &serde_json::json!({ "dataSourceId": "another-source", "evidenceRef": reference }),
    )
    .is_err());
    assert!(evidence(
        "case",
        &serde_json::json!({ "evidenceRef": { "kind": "file" } })
    )
    .is_err());
}

#[test]
fn declared_source_revision_must_match_the_complete_file_reference() {
    let file = reference("source", 7, "catalog");
    let source = file.source().unwrap();
    let actual = evidence(
        "case",
        &serde_json::json!({ "sourceRevision": source, "evidenceRef": file }),
    )
    .unwrap();
    assert_eq!(actual[0].evidence_ref.as_ref(), Some(&file));
    for revision in [
        SourceRevisionRef {
            revision: 8,
            ..source.clone()
        },
        SourceRevisionRef {
            case_id: "another-case".into(),
            ..source.clone()
        },
        SourceRevisionRef {
            source_id: "another-source".into(),
            ..source.clone()
        },
    ] {
        assert!(evidence(
            "case",
            &serde_json::json!({ "sourceRevision": revision, "evidenceRef": file }),
        )
        .is_err());
    }
}
