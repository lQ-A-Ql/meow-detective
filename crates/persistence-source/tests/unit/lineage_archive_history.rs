use super::*;
use crate::lineage_archive::index_key;

#[test]
fn a_verified_history_filter_only_excludes_absent_keys() {
    let mut keys = HistoryKeys::new();
    keys.remember(Index::Head, "prior-head");
    keys.remember(Index::Version, "prior-version");
    assert!(!keys.excludes(Index::Head, "prior-head"));
    assert!(!keys.excludes(Index::Version, "prior-version"));
    assert!(keys.excludes(Index::Head, "prior-version"));
    assert!(keys.excludes(Index::Head, "new-head"));
    // A hash collision can only send an absent key through exact lookup.
    keys.remember(Index::Head, "new-head");
    assert!(!keys.excludes(Index::Head, "new-head"));
}

#[test]
fn history_keeps_a_fixed_budget_past_the_old_limit() {
    let mut keys = HistoryKeys::new();
    for i in 0..300_000 {
        keys.remember(Index::Head, &format!("head-{i}"));
    }
    assert_eq!(
        keys.entries.len() * 8,
        ArchiveHistory::FILTER_BYTES as usize
    );
    for i in 0..300_000 {
        assert!(!keys.excludes(Index::Head, &format!("head-{i}")));
    }
}

#[test]
fn history_index_key_must_match_scope_family_and_ordinal() {
    let name = family(Index::Head);
    let key = index_key("archive", Index::Head, "head", Some(2)).unwrap();
    assert_eq!(
        history_id(name, "archive", 2, &key, &2u64.to_be_bytes()).unwrap(),
        "head"
    );
    assert!(history_id(name, "different", 2, &key, &2u64.to_be_bytes()).is_err());
    assert!(history_id(name, "archive", 1, &key, &2u64.to_be_bytes()).is_err());
    assert!(history_id(name, "archive", 2, &key, &1u64.to_be_bytes()).is_err());
    assert!(history_id(
        family(Index::Version),
        "archive",
        2,
        &key,
        &2u64.to_be_bytes()
    )
    .is_err());
}

#[test]
fn history_memo_isolates_scopes_and_bounds_lru_entries() {
    let mut memo = HistoryMemo::default();
    for i in 0..(MAX_HISTORY_MEMO_SCOPES + 2) {
        let scope = (format!("source-{i}"), 1, "namespace".into());
        let mut keys = HistoryKeys::new();
        keys.remember(Index::Head, &format!("only-{i}"));
        memo.record_scope(scope, &[], Rc::new(keys), false);
    }
    assert_eq!(memo.entries.len(), MAX_HISTORY_MEMO_SCOPES);
    assert!(!memo
        .entries
        .contains_key(&("source-0".into(), 1, "namespace".into())));
    let latest = memo
        .entries
        .get(&(
            format!("source-{}", MAX_HISTORY_MEMO_SCOPES + 1),
            1,
            "namespace".into(),
        ))
        .unwrap();
    assert!(!latest.keys.excludes(
        Index::Head,
        &format!("only-{}", MAX_HISTORY_MEMO_SCOPES + 1)
    ));
    assert!(latest.keys.excludes(Index::Head, "only-0"));
}

#[test]
fn archive_writer_reuses_matching_head_and_checks_conflicts_and_version_fallback() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        FileEntryId,
    };

    let make_record = |logical_key: &str, label: &str, relation: LineageRelationKind| {
        let source = SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        };
        let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
        let receipt =
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "receipt").unwrap();
        let file = EvidenceRef::file(generation, FileEntryId(logical_key.into())).unwrap();
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id,
            logical_key: logical_key.into(),
            subject: file,
            predicate: "observed".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({ "label": label }),
        })
        .unwrap();
        let execution = ExecutionEvidenceLink::new(
            EvidenceRef::assertion(version.identity().clone()).unwrap(),
            "run",
            "work",
            StructureAttemptRef {
                attempt_id: "attempt".into(),
                owner: "owner".into(),
            },
            VerificationClaim::new(
                receipt.clone(),
                VerificationKind::MetadataAnalysis,
                EvidenceScope::subject(),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        (
            receipt,
            NativeRecord {
                version,
                relation,
                execution,
                page: "page".into(),
                position: 0,
                previous: None,
                first_publication: false,
            },
        )
    };

    let dir = tempfile::tempdir().unwrap();
    let (receipt, same) = make_record("k1", "v1", LineageRelationKind::Observation);
    let mut writer = super::super::ArchiveWriter::begin(
        dir.path(),
        &"1".repeat(64),
        0,
        &receipt,
        "namespace",
        2,
    )
    .unwrap();
    let index_name = |index| match index {
        Index::Head => "head",
        Index::Version => "version",
        _ => "other",
    };
    let mut calls = Vec::new();
    writer
        .append(same.clone(), |index, key| {
            calls.push((index_name(index), key.to_owned()));
            Ok(Some(same.clone()))
        })
        .unwrap();
    assert_eq!(calls, vec![("head", "k1".into())]);

    let (_, conflicting) = make_record("k1", "v1", LineageRelationKind::Corroboration);
    let mut conflict_calls = Vec::new();
    let mut writer_conflict = super::super::ArchiveWriter::begin(
        dir.path(),
        &"3".repeat(64),
        0,
        &receipt,
        "namespace",
        1,
    )
    .unwrap();
    let err = writer_conflict
        .append(conflicting, |index, key| {
            conflict_calls.push((index_name(index), key.to_owned()));
            Ok(Some(same.clone()))
        })
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Conflict("archive version content or relation")
    ));
    assert_eq!(conflict_calls, vec![("head", "k1".into())]);

    let (_, newer) = make_record("k2", "v2", LineageRelationKind::Observation);
    let (_, older_head) = make_record("k2", "v1", LineageRelationKind::Observation);
    let mut fallback_calls = Vec::new();
    let mut writer2 = super::super::ArchiveWriter::begin(
        dir.path(),
        &"2".repeat(64),
        0,
        &receipt,
        "namespace",
        1,
    )
    .unwrap();
    writer2
        .append(newer.clone(), |index, key| {
            fallback_calls.push((index_name(index), key.to_owned()));
            if index == Index::Head {
                Ok(Some(older_head.clone()))
            } else {
                Ok(None)
            }
        })
        .unwrap();
    assert_eq!(
        fallback_calls,
        vec![
            ("head", "k2".into()),
            ("version", newer.version.identity().version_id().to_owned()),
        ]
    );
}
