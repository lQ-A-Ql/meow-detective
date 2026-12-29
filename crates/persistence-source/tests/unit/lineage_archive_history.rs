use super::*;
use crate::lineage_archive::{family, index_key};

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
        memo.record_scope_entry(scope, &[], Rc::new(keys), None, false);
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

#[test]
fn archive_history_hits_avoid_fjall_io_and_isolate_prefix_rewinds() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        FileEntryId,
    };

    let build_archive = |dir: &Path, logical_key: &str, label: &str, seq: u64, prior: u64| {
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
        let version_id = version.identity().version_id().to_owned();
        let mut writer = super::super::ArchiveWriter::begin(
            dir,
            &format!("{seq:064x}"),
            prior,
            &receipt,
            "namespace",
            1,
        )
        .unwrap();
        writer
            .append(
                NativeRecord {
                    version,
                    relation: LineageRelationKind::Observation,
                    execution,
                    page: "page".into(),
                    position: 0,
                    previous: None,
                    first_publication: false,
                },
                |_, _| Ok(None),
            )
            .unwrap();
        let seal = writer.seal(&receipt, "namespace").unwrap();
        (
            Registration {
                intent: format!("intent-{seq}"),
                sequence: seq,
                seal,
            },
            version_id,
        )
    };

    let dir = tempfile::tempdir().unwrap();
    let (first, v1) = build_archive(dir.path(), "k1", "v1", 1, 0);
    let (second, v2) = build_archive(dir.path(), "k2", "v2", 2, 1);
    let (branch, vb) = build_archive(dir.path(), "k3", "vb", 3, 1);
    let store = open_store(dir.path(), true).unwrap();
    let cancel = AtomicBool::new(false);
    let mut memo = HistoryMemo::default();

    let mut old_heads = memo
        .prepare(dir.path(), Arc::clone(&store), vec![first.clone()], &cancel)
        .unwrap();
    let mut extended = memo
        .prepare(
            dir.path(),
            Arc::clone(&store),
            vec![first.clone(), second],
            &cancel,
        )
        .unwrap();

    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    assert!(old_heads.lookup(Index::Head, "k1").unwrap().is_some());
    assert!(old_heads.lookup(Index::Version, &v1).unwrap().is_some());
    assert!(old_heads.lookup(Index::Head, "k2").unwrap().is_none());
    assert!(old_heads.lookup(Index::Version, &v2).unwrap().is_none());
    assert!(extended.lookup(Index::Head, "k2").unwrap().is_some());
    assert!(extended.lookup(Index::Version, &v2).unwrap().is_some());
    let stats = persistence_fjall::instrumentation::snapshot();
    persistence_fjall::instrumentation::disable();
    assert_eq!(stats.scan_calls, 0);
    assert_eq!(stats.point_reads, 0);

    let mut rewound = memo
        .prepare(dir.path(), Arc::clone(&store), vec![first.clone()], &cancel)
        .unwrap();
    assert!(rewound.lookup(Index::Head, "k1").unwrap().is_some());
    assert!(rewound.lookup(Index::Head, "k2").unwrap().is_none());

    let mut diverged = memo
        .prepare(dir.path(), store, vec![first, branch], &cancel)
        .unwrap();
    assert!(diverged.lookup(Index::Head, "k1").unwrap().is_some());
    assert!(diverged.lookup(Index::Head, "k2").unwrap().is_none());
    assert!(diverged.lookup(Index::Head, "k3").unwrap().is_some());
    assert!(diverged.lookup(Index::Version, &vb).unwrap().is_some());
    assert!(old_heads.lookup(Index::Head, "k3").unwrap().is_none());
}

#[test]
fn assertion_history_memo_avoids_fjall_io_and_isolates_rewinds_and_conflicts() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        FileEntryId,
    };

    let make = |logical_key: &str, label: &str, relation: LineageRelationKind| {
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
        let record = NativeRecord {
            version,
            relation,
            execution,
            page: "page".into(),
            position: 0,
            previous: None,
            first_publication: false,
        };
        (receipt, record)
    };

    let build = |dir: &Path, logical_key: &str, label: &str, seq: u64, prior: u64| {
        let (receipt, record) = make(logical_key, label, LineageRelationKind::Observation);
        let version_id = record.version.identity().version_id().to_owned();
        let mut writer = super::super::ArchiveWriter::begin(
            dir,
            &format!("{seq:064x}"),
            prior,
            &receipt,
            "namespace",
            1,
        )
        .unwrap();
        writer
            .append_with_assertion_history(record, |_, _| Ok(None))
            .unwrap();
        let seal = writer.seal(&receipt, "namespace").unwrap();
        (
            Registration {
                intent: format!("intent-{seq}"),
                sequence: seq,
                seal,
            },
            version_id,
        )
    };

    let dir = tempfile::tempdir().unwrap();
    let (first, v1) = build(dir.path(), "k1", "v1", 1, 0);
    let (second, v2) = build(dir.path(), "k2", "v2", 2, 1);
    let (branch, vb) = build(dir.path(), "k3", "vb", 3, 1);
    let store = open_store(dir.path(), true).unwrap();
    let cancel = AtomicBool::new(false);
    let mut memo = AssertionHistoryMemo::default();

    let mut old_heads = memo
        .prepare_with_verified(
            dir.path(),
            Arc::clone(&store),
            vec![first.clone()],
            &cancel,
            None,
        )
        .unwrap();
    let mut extended = memo
        .prepare_with_verified(
            dir.path(),
            Arc::clone(&store),
            vec![first.clone(), second],
            &cancel,
            None,
        )
        .unwrap();

    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let hit = old_heads.lookup(Index::Head, "k1").unwrap().unwrap();
    assert_eq!(hit.identity.version_id(), v1);
    assert_eq!(hit.relation, LineageRelationKind::Observation);
    assert!(old_heads.lookup(Index::Head, "k2").unwrap().is_none());
    assert!(extended.lookup(Index::Head, "k2").unwrap().is_some());
    assert!(extended.lookup(Index::Version, &v2).unwrap().is_some());
    let stats = persistence_fjall::instrumentation::snapshot();
    persistence_fjall::instrumentation::disable();
    assert_eq!(stats.scan_calls, 0);
    assert_eq!(stats.point_reads, 0);

    let mut rewound = memo
        .prepare_with_verified(
            dir.path(),
            Arc::clone(&store),
            vec![first.clone()],
            &cancel,
            None,
        )
        .unwrap();
    assert!(rewound.lookup(Index::Head, "k1").unwrap().is_some());
    assert!(rewound.lookup(Index::Head, "k2").unwrap().is_none());

    let mut diverged = memo
        .prepare_with_verified(dir.path(), store, vec![first, branch], &cancel, None)
        .unwrap();
    assert!(diverged.lookup(Index::Head, "k3").unwrap().is_some());
    assert!(diverged.lookup(Index::Version, &vb).unwrap().is_some());
    assert!(old_heads.lookup(Index::Head, "k3").unwrap().is_none());

    let (receipt, same) = make("k1", "v1", LineageRelationKind::Observation);
    let (_, conflict) = make("k1", "v1", LineageRelationKind::Corroboration);
    let mut writer = super::super::ArchiveWriter::begin(
        dir.path(),
        &"9".repeat(64),
        0,
        &receipt,
        "namespace",
        2,
    )
    .unwrap();
    writer
        .append_with_assertion_history(same, |index, key| old_heads.lookup(index, key))
        .unwrap();
    assert!(matches!(
        writer.append_with_assertion_history(conflict, |_, _| Ok(None)),
        Err(Error::Conflict("archive version content or relation"))
    ));
}

#[test]
fn assertion_history_handles_many_records_binary_digests_and_tamper() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        FileEntryId,
    };

    const COUNT: usize = 120;
    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case-many".into(),
        source_id: "src-many".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
    let receipt = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "rcpt-many",
    )
    .unwrap();
    let mut writer = super::super::ArchiveWriter::begin(
        dir.path(),
        &"f".repeat(64),
        0,
        &receipt,
        "namespace",
        COUNT as u64,
    )
    .unwrap();
    let mut expected = Vec::with_capacity(COUNT);
    for i in 0..COUNT {
        let subject =
            EvidenceRef::file(generation.clone(), FileEntryId(format!("file-{i}"))).unwrap();
        let logical_key = format!("z-key-{:03}", COUNT - 1 - i);
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id.clone(),
            logical_key: logical_key.clone(),
            subject,
            predicate: "native-namespace-record".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({ "n": i }),
        })
        .unwrap();
        let content_sha256 = version.content_sha256().to_owned();
        let version_id = version.identity().version_id().to_owned();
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
        writer
            .append_with_assertion_history(
                NativeRecord {
                    version,
                    relation: LineageRelationKind::Observation,
                    execution,
                    page: "page".into(),
                    position: i as u32,
                    previous: None,
                    first_publication: false,
                },
                |_, _| Ok(None),
            )
            .unwrap();
        expected.push((logical_key, version_id, content_sha256));
    }
    let seal = writer.seal(&receipt, "namespace").unwrap();
    let reg = Registration {
        intent: "intent-many".into(),
        sequence: 5,
        seal: seal.clone(),
    };
    let store = open_store(dir.path(), false).unwrap();
    let cancel = AtomicBool::new(false);
    let mut memo = AssertionHistoryMemo::default();
    let mut history = memo
        .prepare_with_verified(
            dir.path(),
            Arc::clone(&store),
            std::slice::from_ref(&reg).to_vec(),
            &cancel,
            None,
        )
        .unwrap();
    for (logical_key, version_id, content_sha256) in &expected {
        let head = history.lookup(Index::Head, logical_key).unwrap().unwrap();
        assert_eq!(head.identity.case_id(), "case-many");
        assert_eq!(head.identity.version_id(), version_id);
        assert_eq!(&head.content_sha256, content_sha256);
        let ver = history.lookup(Index::Version, version_id).unwrap().unwrap();
        assert_eq!(ver.identity.logical_key(), logical_key);
        assert_eq!(&ver.content_sha256, content_sha256);
    }

    let bad_key = index_key(&seal.storage_key, Index::Version, &expected[0].1, Some(1)).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: persistence_fjall::KeyspaceName::Meta,
                key: bad_key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    let mut fresh_memo = AssertionHistoryMemo::default();
    assert!(fresh_memo
        .prepare_with_verified(dir.path(), store, vec![reg], &cancel, None)
        .is_err());
}
