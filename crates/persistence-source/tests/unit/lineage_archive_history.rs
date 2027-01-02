use super::*;
use crate::lineage_archive::reader::open;
use crate::lineage_archive::{family, index_key, open_store, NativeRecord};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use std::{path::Path, sync::atomic::AtomicBool};

#[test]
fn a_verified_history_filter_only_excludes_absent_keys() {
    let mut keys = HistoryKeys::with_words(256 * 1024);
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
    let mut keys = HistoryKeys::with_words(256 * 1024);
    for i in 0..300_000 {
        keys.remember(Index::Head, &format!("head-{i}"));
    }
    assert_eq!(keys.entries.len() * 8, 2 * 1024 * 1024);
    for i in 0..300_000 {
        assert!(!keys.excludes(Index::Head, &format!("head-{i}")));
    }
}

#[test]
fn history_index_key_must_match_scope_family_and_ordinal() {
    let name = family(Index::Head);
    let prefix =
        persistence_fjall::encode_key(name, &[persistence_fjall::KeyPart::Text("archive".into())])
            .unwrap();
    let key = index_key("archive", Index::Head, "head", Some(2)).unwrap();
    assert_eq!(
        parse_index_entry(&prefix, 2, &key, &2u64.to_be_bytes()).unwrap(),
        ("head", 2)
    );
    let other_prefix = persistence_fjall::encode_key(
        name,
        &[persistence_fjall::KeyPart::Text("different".into())],
    )
    .unwrap();
    assert!(parse_index_entry(&other_prefix, 2, &key, &2u64.to_be_bytes()).is_err());
    assert!(parse_index_entry(&prefix, 1, &key, &2u64.to_be_bytes()).is_err());
    assert!(parse_index_entry(&prefix, 2, &key, &1u64.to_be_bytes()).is_err());
    let ver_prefix = persistence_fjall::encode_key(
        family(Index::Version),
        &[persistence_fjall::KeyPart::Text("archive".into())],
    )
    .unwrap();
    assert!(parse_index_entry(&ver_prefix, 2, &key, &2u64.to_be_bytes()).is_err());
}

#[test]
fn verified_history_reuses_slots_and_isolates_rewinds_and_failed_extensions() {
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
    let (third, _) = build(dir.path(), "k4", "v4", 4, 2);
    let store = open_store(dir.path(), false).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: persistence_fjall::KeyspaceName::Meta,
                key: super::super::record_key(&third.seal.storage_key, 1).unwrap(),
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    let cancel = AtomicBool::new(false);
    let reader = open(dir.path()).unwrap();
    check_namespace_preparation(dir.path(), &first, &third);

    let old_heads = reader
        .prepare_assertion_history(vec![first.clone()], &cancel)
        .unwrap();
    // P0-1 index-only history preparation verifies index digests without reading
    // every record body; reading the missing record fails with Conflict.
    let damaged_history = reader
        .prepare_assertion_history(vec![first.clone(), second.clone(), third], &cancel)
        .unwrap();
    assert!(matches!(
        damaged_history.lookup(Index::Head, "k4"),
        Err(Error::Conflict(_))
    ));
    let extended = reader
        .prepare_assertion_history(vec![first.clone(), second], &cancel)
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
    assert!(stats.scan_calls > 0);
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
            .count(),
        0,
        "direct Fjall history must not create SQLite scratch files"
    );

    let rewound = reader
        .prepare_assertion_history(vec![first.clone()], &cancel)
        .unwrap();
    assert!(rewound.lookup(Index::Head, "k1").unwrap().is_some());
    assert!(rewound.lookup(Index::Head, "k2").unwrap().is_none());

    let diverged = reader
        .prepare_assertion_history(vec![first, branch], &cancel)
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

fn check_namespace_preparation(root: &Path, intact: &Registration, damaged: &Registration) {
    use persistence_sqlite::{
        repositories::{EvidenceLineageRepo, ProjectionSession},
        test_fixtures::insert_case,
        CaseWriteSession,
    };
    let db = CaseWriteSession::open_or_create(&root.join("app.db")).unwrap();
    db.run_migrations().unwrap();
    insert_case(&db, "case", "Archive verification").unwrap();
    let repo = EvidenceLineageRepo::new(&db);
    let cancel = AtomicBool::new(false);
    let valid = repo
        .prepare_archive_registration("case", intact.seal.clone(), &cancel)
        .unwrap();
    drop(valid.hold_for_commit().unwrap());
    assert!(matches!(
        repo.prepare_archive_registration("case", damaged.seal.clone(), &cancel),
        Err(Error::Conflict("archive content"))
    ));
    let mut session = ProjectionSession::new(&db, "case", 3, 4096).unwrap();
    let mut pending = session
        .start_archive_registration(&db, damaged.seal.clone(), &cancel)
        .unwrap();
    assert!(matches!(
        pending.advance(&cancel, None),
        Err(Error::Conflict("archive content"))
    ));
    assert!(pending.finish().is_err());
}

#[test]
fn assertion_history_batches_share_verified_locations_and_reject_stale_handles() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        FileEntryId,
    };

    const COUNT: usize = 513;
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
    let reader = open(dir.path()).unwrap();
    let seal = writer
        .seal_for_publication(&receipt, "namespace", reader.as_ref())
        .unwrap();
    check_index_reuse(dir.path(), reader.as_ref(), &seal);
    let reg = Registration {
        intent: "intent-many".into(),
        sequence: 5,
        seal: seal.clone(),
    };
    let store = open_store(dir.path(), false).unwrap();
    let cancel = AtomicBool::new(false);
    reader
        .prepare_lookup(std::slice::from_ref(&reg), &cancel)
        .unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let history = reader
        .prepare_assertion_history(vec![reg.clone()], &cancel)
        .unwrap();
    let mut keys: Vec<_> = expected.iter().map(|row| row.0.as_str()).collect();
    keys.extend([expected[0].0.as_str(), "unknown"]);
    let versions: Vec<_> = expected.iter().map(|row| row.1.as_str()).collect();
    let heads = history.lookup_many(Index::Head, &keys).unwrap();
    let by_version = history.lookup_many(Index::Version, &versions).unwrap();
    let stats = persistence_fjall::instrumentation::snapshot();
    persistence_fjall::instrumentation::disable();
    assert!(stats.scan_calls > 0);
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
            .count(),
        0
    );
    assert_eq!(heads.len(), expected.len());
    assert_eq!(by_version.len(), expected.len());
    for (logical_key, version_id, content_sha256) in &expected {
        let head = &heads[logical_key];
        assert_eq!(head.identity.case_id(), "case-many");
        assert_eq!(head.identity.version_id(), version_id);
        assert_eq!(&head.content_sha256, content_sha256);
        let ver = &by_version[version_id];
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
    assert!(reader
        .prepare_assertion_history(vec![reg], &cancel)
        .is_err());
    assert!(matches!(
        history.lookup_many(Index::Head, &keys),
        Err(Error::ArchiveHistoryChanged)
    ));
    assert!(history.lookup_many(Index::Version, &versions).is_err());
}

fn check_index_reuse(
    root: &Path,
    reader: &dyn persistence_sqlite::repositories::ArchiveRead,
    seal: &persistence_sqlite::repositories::ArchiveSeal,
) {
    let verify = |reader: &dyn persistence_sqlite::repositories::ArchiveRead| {
        persistence_fjall::instrumentation::enable();
        persistence_fjall::instrumentation::reset();
        let verified = reader
            .start_verification(seal)
            .unwrap()
            .advance(
                &AtomicBool::new(false),
                None,
                &mut |_| panic!("namespace parents"),
                &mut |_| panic!("namespace subjects"),
            )
            .unwrap()
            .unwrap();
        drop(verified.proof.hold_for_commit().unwrap());
        let stats = persistence_fjall::instrumentation::snapshot();
        persistence_fjall::instrumentation::disable();
        stats
    };
    let fresh = verify(reader);
    assert_eq!(fresh.scan_calls, 1);
    assert_eq!(fresh.scan_entries, seal.count);
    let cold = verify(open(root).unwrap().as_ref());
    assert_eq!(cold.scan_calls, 10);
    assert!(cold.scan_entries > fresh.scan_entries);
}
