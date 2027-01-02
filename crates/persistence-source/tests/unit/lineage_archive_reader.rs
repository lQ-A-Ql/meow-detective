use super::cache::{ARCHIVE_CACHE_SCOPES, PROOF_CACHE_MAX_LEVEL_WIDTH, PROOF_NODE_CACHE_LIMIT};
use super::*;

#[path = "lineage_archive_reader/p0.rs"]
mod p0;
#[path = "lineage_archive_reader/p1.rs"]
mod p1;
#[path = "lineage_archive_reader/pve.rs"]
mod pve;

#[test]
fn repeated_upper_nodes_are_loaded_once_per_archive_scope() {
    let mut nodes = ProofNodes::default();
    let mut reads = 0;
    for _ in 0..10_000 {
        for (archive, value) in [("first", 7), ("second", 8)] {
            let scope = nodes.scope(archive);
            let hash = nodes
                .get((scope, 9, 27), 256, || {
                    reads += 1;
                    Ok([value; 32])
                })
                .unwrap();
            assert_eq!(hash, [value; 32]);
        }
    }
    assert_eq!(reads, 2);
    for n in 2..=ARCHIVE_CACHE_SCOPES {
        nodes.scope(&format!("archive-{n}"));
    }
    assert_eq!(nodes.scopes.len(), 1);
    assert!(nodes.nodes.is_empty());
}

#[test]
fn proof_node_cache_bypasses_wide_levels_and_respects_capacity() {
    let mut nodes = ProofNodes::default();
    let scope = nodes.scope("one");
    for val in [1, 2] {
        assert_eq!(
            nodes
                .get((scope, 0, 1), PROOF_CACHE_MAX_LEVEL_WIDTH + 1, || Ok(
                    [val; 32]
                ))
                .unwrap(),
            [val; 32]
        );
    }
    assert!(nodes.nodes.is_empty());
    for position in 0..PROOF_NODE_CACHE_LIMIT as u64 {
        nodes
            .get((scope, 10, position), 4096, || Ok([0; 32]))
            .unwrap();
    }
    let another = nodes.scope("another");
    assert_eq!(
        nodes.get((another, 10, 0), 4096, || Ok([7; 32])).unwrap(),
        [7; 32]
    );
    assert_eq!(
        nodes
            .get((another, 10, 0), 4096, || panic!("cached"))
            .unwrap(),
        [7; 32]
    );
    assert_eq!(nodes.nodes.len(), PROOF_NODE_CACHE_LIMIT);
    assert!(!nodes.nodes.contains_key(&(scope, 10, 0)));
}

#[test]
fn record_scan_verifies_the_complete_sequence() {
    use persistence_fjall::{DatabaseConfig, PersistMode, WriteAction};

    let directory = tempfile::tempdir().unwrap();
    let store = SourceStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let seal = ArchiveSeal {
        manifest: "manifest".into(),
        storage_key: "scope".into(),
        root: "unused".into(),
        index_digest: "unused".into(),
        receipt_id: "receipt".into(),
        count: 4,
        source_id: "source".into(),
        revision: 1,
        kind: "native-processing".into(),
        prior_sequence: 0,
    };
    // Ordinal zero shares the record prefix but stores the seal.
    let rows = (0..=seal.count)
        .map(|ordinal| WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: record_key(&seal.storage_key, ordinal).unwrap(),
            value: ordinal.to_be_bytes().to_vec(),
        })
        .collect::<Vec<_>>();
    store
        .database()
        .write_batch(&rows, PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.database().read_snapshot();
    let mut seen = Vec::new();
    let complete = super::super::scan::walk_from(&snapshot, &seal, 0, None, |ordinal, bytes| {
        assert_eq!(bytes, ordinal.to_be_bytes());
        seen.push(ordinal);
        Ok(())
    })
    .unwrap();
    assert!(complete);
    assert_eq!(seen, [1, 2, 3, 4]);
}

#[test]
fn reference_locator_rejects_unverified_indexes() {
    use persistence_fjall::{DatabaseConfig, PersistMode, WriteAction};
    use std::sync::atomic::AtomicBool;

    let dir = tempfile::tempdir().unwrap();
    let store = SourceStore::open(dir.path().join("fixture"), DatabaseConfig::default()).unwrap();
    let mut seal = ArchiveSeal {
        manifest: "manifest".into(),
        storage_key: "scope".into(),
        root: "unused".into(),
        index_digest: "untrusted".into(),
        receipt_id: "receipt".into(),
        count: 1,
        source_id: "source".into(),
        revision: 1,
        kind: "namespace".into(),
        prior_sequence: 0,
    };
    let store = Arc::new(store);
    let entries = [Index::Reference, Index::Head, Index::Version].map(|index| WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: index_key(&seal.storage_key, index, "test-ref", Some(1)).unwrap(),
        value: 1u64.to_be_bytes().to_vec(),
    });
    let seal_key = record_key(&seal.storage_key, 0).unwrap();
    store
        .database()
        .write_batch(&entries, PersistMode::SyncAll)
        .unwrap();
    let mut scan = super::super::scan::IndexScan::new();
    assert!(scan
        .advance_with_prefix(
            &store.database().read_snapshot(),
            &seal.storage_key,
            None,
            |_, _, _, _| Ok(())
        )
        .unwrap());
    let digest = scan.finish();
    let cancel = AtomicBool::new(false);
    assert_ne!(digest, seal.index_digest);
    store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: seal_key.clone(),
                value: serde_json::to_vec(&seal).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    let registration = |seal| Registration {
        intent: "intent".into(),
        sequence: 1,
        seal,
    };
    let scope = domain::structure::SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    let cache = Default::default();
    let view = Default::default();
    let verified = Rc::new(Default::default());
    let prepare = |entries: &[Registration]| {
        prepared_lookup::prepare(
            &cache,
            &view,
            Arc::clone(&store),
            &verified,
            entries,
            &cancel,
        )?
        .prepare_reference_lookup(&scope, entries, &cancel)
    };
    assert!(matches!(
        prepare(&[registration(seal.clone())]),
        Err(Error::Conflict("archive lookup index"))
    ));

    seal.index_digest = digest;
    store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: seal_key,
                value: serde_json::to_vec(&seal).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    // P0-1 index-only preparation does not scan record bodies; querying the
    // missing record fails with Conflict instead of serving unverified state.
    let (_, mut lookup_missing) = prepare(&[registration(seal.clone())]).unwrap();
    assert!(matches!(
        lookup_missing(&["test-ref".into()]),
        Err(Error::Conflict(_))
    ));
    let reader = Reader {
        store: Arc::clone(&store),
        view: Default::default(),
        root: dir.path().to_owned(),
        lookup: Default::default(),
        verified_indexes: Default::default(),
    };
    let mut verification = reader.start_verification(&seal).unwrap();
    assert!(matches!(
        verification.advance(&cancel, None, &mut |_| Ok(vec![]), &mut |_| Ok(
            Default::default()
        )),
        Err(Error::Conflict("archive content"))
    ));
    let (_, mut empty) = prepare(&[]).unwrap();
    assert!(empty(&["absent-ref".into()]).unwrap().is_empty());
}

#[test]
fn archive_history_appends_verified_suffix_and_preserves_scope_and_versions() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        ArtifactId, FileEntryId,
    };
    use std::sync::atomic::AtomicBool;

    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    let build = |source: &SourceRevisionRef, text: &str, seq: u64, prior: u64, kind: &str| {
        let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
        let receipt =
            ReceiptRef::new(ReceiptKind::SnapshotAnalysis, generation.clone(), "receipt").unwrap();
        let file = EvidenceRef::file(generation.clone(), FileEntryId(text.into())).unwrap();
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id.clone(),
            logical_key: text.into(),
            subject: if kind == "native-processing" {
                EvidenceRef::artifact(generation, ArtifactId(text.into())).unwrap()
            } else {
                file.clone()
            },
            predicate: "observed".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: if kind == "native-processing" {
                vec![file.clone()]
            } else {
                vec![]
            },
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({"file": text}),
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
        let mut writer = super::super::ArchiveWriter::begin(
            dir.path(),
            &format!("{seq:064x}"),
            prior,
            &receipt,
            kind,
            1,
        )
        .unwrap();
        writer
            .append_with_assertion_history(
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
        let seal = writer.seal(&receipt, kind).unwrap();
        (
            Registration {
                intent: text.into(),
                sequence: seq,
                seal,
            },
            file,
        )
    };
    let (first, file_a) = build(&source, "first", 1, 0, "namespace");
    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let first_record = reader
        .scan(&first, Index::Head, "first", 0, 1)
        .unwrap()
        .pop()
        .unwrap()
        .record;
    let first_version = first_record.version.identity().version_id().to_owned();
    let old_archive_lookup = reader
        .prepare_lookup(std::slice::from_ref(&first), &cancel)
        .unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    for _ in 0..64 {
        let (sequence, record) = old_archive_lookup
            .lookup_version(&first_version)
            .unwrap()
            .unwrap();
        assert_eq!(sequence, 1);
        assert_eq!(record.version, first_record.version);
        assert!(old_archive_lookup
            .lookup_version("missing-version")
            .unwrap()
            .is_none());
        for index in [Index::Reference, Index::BySubject] {
            let records = old_archive_lookup
                .scan(
                    &first,
                    index,
                    &file_a.canonical_id().unwrap(),
                    Some(0),
                    2,
                    false,
                )
                .unwrap()
                .unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].record.version, first_record.version);
        }
        let subject_rev = old_archive_lookup
            .scan(
                &first,
                Index::BySubject,
                &file_a.canonical_id().unwrap(),
                None,
                1,
                true,
            )
            .unwrap()
            .unwrap();
        assert_eq!(subject_rev[0].ordinal, 1);
        assert!(old_archive_lookup
            .scan(&first, Index::Head, "first", None, 1, true)
            .unwrap()
            .is_none());
    }
    let stats = persistence_fjall::instrumentation::snapshot();
    // 4 calls per loop: Version hit + Reference + BySubject fwd + BySubject rev;
    // "missing-version" is excluded by HistoryKeys with 0 scans.
    assert_eq!(stats.scan_calls, 64 * 4);
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp"))
            .count(),
        0,
        "direct Fjall lookup must not create SQLite scratch files"
    );
    persistence_fjall::instrumentation::disable();
    assert!(old_archive_lookup
        .scan(
            &first,
            Index::BySubject,
            &file_a.canonical_id().unwrap(),
            Some(0),
            0,
            false
        )
        .is_err());
    assert!(old_archive_lookup
        .scan(
            &first,
            Index::BySubject,
            &file_a.canonical_id().unwrap(),
            Some(u64::MAX),
            1,
            false
        )
        .unwrap()
        .unwrap()
        .is_empty());
    let id_a = file_a.canonical_id().unwrap();
    let (_, mut old_lookup) = old_archive_lookup
        .prepare_reference_lookup(&source, std::slice::from_ref(&first), &cancel)
        .unwrap();
    let old_heads = reader
        .prepare_assertion_history(vec![first.clone()], &cancel)
        .unwrap();
    let (_, mut same_lookup) = old_archive_lookup
        .prepare_reference_lookup(&source, std::slice::from_ref(&first), &cancel)
        .unwrap();
    assert_eq!(
        lookup_one(&mut *old_lookup, &id_a).unwrap(),
        Some(file_a.clone())
    );
    assert_eq!(
        lookup_one(&mut *same_lookup, &id_a).unwrap(),
        Some(file_a.clone())
    );
    assert!(old_heads.lookup(Index::Head, "first").unwrap().is_some());

    let (second, file_b) = build(&source, "second", 2, 1, "namespace");
    let id_b = file_b.canonical_id().unwrap();
    let changed = [first.clone(), second.clone()];
    let second_record = reader
        .scan(&second, Index::Head, "second", 0, 1)
        .unwrap()
        .pop()
        .unwrap()
        .record;
    let second_version = second_record.version.identity().version_id().to_owned();
    let new_lookup = reader.prepare_lookup(&changed, &cancel).unwrap();
    assert!(old_archive_lookup
        .lookup_version(&second_version)
        .unwrap()
        .is_none());
    assert_eq!(
        new_lookup
            .lookup_version(&second_version)
            .unwrap()
            .unwrap()
            .0,
        2
    );
    assert_eq!(
        new_lookup
            .lookup_version(&first_version)
            .unwrap()
            .unwrap()
            .1
            .version,
        first_record.version
    );
    let mut incorrect = changed.clone();
    incorrect[1].seal.root.push('x');
    assert!(new_lookup
        .prepare_reference_lookup(&source, &incorrect, &cancel)
        .is_err());
    assert!(reader
        .prepare_assertion_history(incorrect.to_vec(), &cancel)
        .is_err());
    assert!(reader.prepare_lookup(&incorrect, &cancel).is_err());
    assert!(old_archive_lookup
        .lookup_version(&first_version)
        .unwrap()
        .is_some());
    // Failed verification leaves both previously validated views untouched.
    assert_eq!(
        lookup_one(&mut *old_lookup, &id_a).unwrap(),
        Some(file_a.clone())
    );
    let (_, mut new_lookup) = new_lookup
        .prepare_reference_lookup(&source, &changed, &cancel)
        .unwrap();
    assert!(lookup_one(&mut *old_lookup, &id_a).is_err());
    assert_eq!(
        lookup_one(&mut *new_lookup, &id_a).unwrap(),
        Some(file_a.clone())
    );
    let mut ids = (0..260).map(|i| format!("unknown-{i}")).collect::<Vec<_>>();
    ids[0] = id_a.clone();
    ids[259] = id_b.clone();
    let matches = new_lookup(&ids).unwrap();
    assert_eq!(matches.len(), 2);
    assert!(matches
        .get(&id_a)
        .is_some_and(|saved| saved.matches(&file_a)));
    assert!(matches
        .get(&id_b)
        .is_some_and(|saved| saved.matches(&file_b)));
    let heads = reader
        .prepare_assertion_history(changed.to_vec(), &cancel)
        .unwrap();
    assert!(heads.lookup(Index::Head, "first").unwrap().is_some());
    assert!(heads.lookup(Index::Head, "second").unwrap().is_some());
    assert!(old_heads.lookup(Index::Head, "second").unwrap().is_none());

    // A changed prefix does not expose records from a registration outside the list.
    let (_, mut rewound) = old_archive_lookup
        .prepare_reference_lookup(&source, std::slice::from_ref(&first), &cancel)
        .unwrap();
    assert_eq!(
        lookup_one(&mut *rewound, &id_a).unwrap(),
        Some(file_a.clone())
    );
    assert!(lookup_one(&mut *rewound, &id_b).unwrap().is_none());
    let heads = reader
        .prepare_assertion_history(vec![first], &cancel)
        .unwrap();
    assert!(heads.lookup(Index::Head, "second").unwrap().is_none());
    assert!(old_archive_lookup
        .prepare_reference_lookup(
            &SourceRevisionRef {
                revision: 2,
                ..source.clone()
            },
            &changed,
            &cancel,
        )
        .is_err());
    let mut history = changed.to_vec();
    for i in 3..21 {
        let other = SourceRevisionRef {
            source_id: format!("source-{i}"),
            ..source.clone()
        };
        let (archive, file) = build(&other, "first", i, 0, "namespace");
        history.push(archive.clone());
        let (_, mut lookup) = reader
            .prepare_lookup(&history, &cancel)
            .unwrap()
            .prepare_reference_lookup(&other, std::slice::from_ref(&archive), &cancel)
            .unwrap();
        assert_eq!(
            lookup_one(&mut *lookup, &file.canonical_id().unwrap()).unwrap(),
            Some(file)
        );
        let branch = reader
            .prepare_assertion_history(vec![archive], &cancel)
            .unwrap();
        assert!(branch.lookup(Index::Head, "first").unwrap().is_some());
    }
    // Rotating through more than the old caps cannot evict this source.
    assert_eq!(lookup_one(&mut *rewound, &id_a).unwrap(), Some(file_a));

    // A verified private archive is invisible until its registration joins the prefix.
    let processing_source = SourceRevisionRef {
        source_id: "processing-source".into(),
        ..source
    };
    let (processing, file) = build(&processing_source, "processed", 22, 0, "native-processing");
    let id = file.canonical_id().unwrap();
    let mut records = Vec::new();
    reader
        .verify_records(&processing, &mut |record| {
            records.push(record.clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(records.len(), 1);
    let mut changed = records[0].clone();
    let original = &records[0].execution;
    changed.execution = ExecutionEvidenceLink::new(
        original.subject().clone(),
        original.run_id(),
        "different-work",
        original.attempt().clone(),
        original.verification().clone(),
    )
    .unwrap();
    let mut spill = super::registration::RegistrationWriter::open(dir.path()).unwrap();
    assert!(matches!(
        spill.push_batch(
            &[records[0].clone(), changed],
            &mut |parents| Ok(vec![false; parents.len()]),
            &mut |_| Ok(Default::default())
        ),
        Err(Error::Conflict("archive execution binding"))
    ));
    let prepared = reader
        .start_verification(&processing.seal)
        .unwrap()
        .advance(
            &cancel,
            None,
            &mut |parents| {
                assert_eq!(parents, &[&file]);
                Ok(vec![true; parents.len()])
            },
            &mut |_| Ok(Default::default()),
        )
        .unwrap()
        .unwrap();
    let prepared = prepared.processing.unwrap();
    assert_eq!(prepared.execution(), Some(original));
    prepared
        .visit_batches(&mut |rows| {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].execution_subject, original.subject());
            assert_eq!(rows[0].subject, &records[0].version.definition().subject);
            assert_eq!(
                rows[0].fixed_inputs,
                records[0].version.definition().fixed_inputs
            );
            assert_eq!(rows[0].historical_parents, &[true]);
            Ok(())
        })
        .unwrap();
    drop(prepared);
    let (_, mut private) = old_archive_lookup
        .prepare_reference_lookup(&processing_source, &[], &cancel)
        .unwrap();
    assert!(lookup_one(&mut *private, &id).unwrap().is_none());
    let mut incorrect = processing.clone();
    incorrect.seal.root.push('x');
    assert!(old_archive_lookup
        .prepare_reference_lookup(&processing_source, &[incorrect], &cancel)
        .is_err());
    let cold = open(dir.path()).unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let (_, mut cold_lookup) = cold
        .prepare_lookup(std::slice::from_ref(&processing), &cancel)
        .unwrap()
        .prepare_reference_lookup(
            &processing_source,
            std::slice::from_ref(&processing),
            &cancel,
        )
        .unwrap();
    let cold_reads = persistence_fjall::instrumentation::snapshot().scan_entries;
    assert!(cold_reads > 0);
    let versions = reader
        .prepare_lookup(std::slice::from_ref(&processing), &cancel)
        .unwrap();
    persistence_fjall::instrumentation::reset();
    let (_, mut warm_lookup) = versions
        .prepare_reference_lookup(
            &processing_source,
            std::slice::from_ref(&processing),
            &cancel,
        )
        .unwrap();
    assert_eq!(
        persistence_fjall::instrumentation::snapshot().scan_entries,
        0
    );
    assert_eq!(
        lookup_one(&mut *cold_lookup, &id).unwrap(),
        Some(file.clone())
    );
    assert_eq!(lookup_one(&mut *warm_lookup, &id).unwrap(), Some(file));

    let version_id = records[0].version.identity().version_id().to_owned();
    assert!(old_archive_lookup.lookup_version(&first_version).is_err());
    assert_eq!(
        versions
            .lookup_version(&version_id)
            .unwrap()
            .unwrap()
            .1
            .version,
        records[0].version
    );
    let subject_id = records[0]
        .version
        .definition()
        .subject
        .canonical_id()
        .unwrap();
    assert!(versions
        .scan(
            &processing,
            Index::Execution,
            records[0].execution.id(),
            Some(0),
            2,
            false
        )
        .unwrap()
        .is_none());
    assert!(versions
        .scan(&processing, Index::ByInput, &id, Some(0), 2, false)
        .unwrap()
        .is_none());
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let by_ref = versions
        .scan(&processing, Index::Reference, &id, Some(0), 2, false)
        .unwrap()
        .unwrap();
    let by_ref_none = versions
        .scan(&processing, Index::Reference, &id, None, 2, false)
        .unwrap()
        .unwrap();
    let by_ref_rev = versions
        .scan(&processing, Index::Reference, &id, None, 2, true)
        .unwrap()
        .unwrap();
    let by_subject = versions
        .scan(
            &processing,
            Index::BySubject,
            &subject_id,
            Some(0),
            2,
            false,
        )
        .unwrap()
        .unwrap();
    assert_eq!(by_ref.len(), 1);
    assert_eq!(by_ref_none.len(), 1);
    assert_eq!(by_ref_rev.len(), 1);
    assert_eq!(by_subject.len(), 1);
    assert_eq!(by_ref[0].record.version, by_subject[0].record.version);
    let inspected = versions
        .inspect_subject(&processing_source.case_id, &processing_source, &subject_id)
        .unwrap();
    assert_eq!(
        inspected.matched_reference.as_ref(),
        Some(&records[0].version.definition().subject)
    );
    assert!(inspected.outputs.is_empty());
    assert!(
        persistence_fjall::instrumentation::snapshot().point_reads > 0,
        "direct Fjall reads verify inclusion proofs from the store"
    );
    persistence_fjall::instrumentation::disable();
    for (index, matched, mismatched) in [
        (Index::Version, version_id.as_str(), "other-version"),
        (
            Index::Head,
            records[0].version.identity().logical_key(),
            "other-head",
        ),
        (Index::Execution, records[0].execution.id(), "other-exec"),
        (
            Index::ByAssertion,
            records[0]
                .execution
                .subject()
                .canonical_id()
                .unwrap()
                .as_str(),
            "other-assert",
        ),
        (Index::BySubject, subject_id.as_str(), "other-subject"),
        (Index::Reference, id.as_str(), "other-ref"),
        (Index::ByInput, id.as_str(), "other-input"),
        (
            Index::AnalysisObject,
            records[0].version.definition().subject.local_id().unwrap(),
            "other-obj",
        ),
    ] {
        assert!(super::super::matches_index(&records[0], index, matched).unwrap());
        assert!(!super::super::matches_index(&records[0], index, mismatched).unwrap());
    }
    let cold_versions = cold
        .prepare_lookup(std::slice::from_ref(&processing), &cancel)
        .unwrap();
    assert_eq!(
        cold_versions
            .lookup_version(&version_id)
            .unwrap()
            .unwrap()
            .1
            .version,
        records[0].version
    );
    assert!(reader
        .prepare_lookup(std::slice::from_ref(&processing), &AtomicBool::new(true))
        .is_err());
    let store = super::super::open_store(dir.path(), false).unwrap();
    let key = index_key(
        &processing.seal.storage_key,
        Index::Version,
        &version_id,
        Some(1),
    )
    .unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(versions.lookup_version(&version_id).is_err());
    assert!(lookup_one(&mut *warm_lookup, &id).is_err());
    assert!(versions
        .prepare_reference_lookup(
            &processing_source,
            std::slice::from_ref(&processing),
            &cancel,
        )
        .is_err());
    assert!(reader
        .prepare_lookup(std::slice::from_ref(&processing), &cancel)
        .is_err());

    let encoded = serde_json::to_vec(&records[0]).unwrap();
    let decoded =
        super::registration::decode_registration_record(&processing.seal, &encoded).unwrap();
    use super::registration::RegistrationInput;
    assert_eq!(decoded.execution(), records[0].execution());
    assert_eq!(decoded.subject(), records[0].subject());
    assert_eq!(decoded.fixed_inputs(), records[0].fixed_inputs());
    let mut wrong_seal = processing.seal.clone();
    wrong_seal.receipt_id = "other-receipt".into();
    assert!(matches!(
        super::registration::decode_registration_record(&wrong_seal, &encoded),
        Err(Error::Conflict("archive execution receipt"))
    ));
}

fn lookup_one(
    lookup: &mut persistence_sqlite::repositories::HistoricalReferenceLookup,
    id: &str,
) -> persistence_sqlite::repositories::LineageRepoResult<
    Option<domain::evidence_lineage::EvidenceRef>,
> {
    lookup(&[id.to_owned()])?
        .remove(id)
        .map(persistence_sqlite::repositories::HistoricalFileReference::into_evidence_ref)
        .transpose()
}

#[test]
fn inspect_subject_returns_content_dependency_outputs_and_detects_tamper() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        ArtifactId, FileEntryId,
    };

    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "dep-src".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "c".repeat(64)).unwrap();
    let receipt = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "dep-rcpt",
    )
    .unwrap();
    let file = EvidenceRef::file(generation.clone(), FileEntryId("f-1".into())).unwrap();
    let subject = EvidenceRef::artifact(generation, ArtifactId("art-1".into())).unwrap();
    let version = AssertionSemanticVersion::new(AssertionDefinition {
        case_id: source.case_id.clone(),
        logical_key: "dep-key".into(),
        subject: subject.clone(),
        predicate: "native-parser-record".into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: vec![file.clone()],
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "test".into(),
        parser_id: "fixture".into(),
        parser_version: "1".into(),
        policy_version: "1".into(),
        payload: serde_json::json!({ "ok": true }),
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
    let mut writer = super::super::ArchiveWriter::begin(
        dir.path(),
        &"d".repeat(64),
        0,
        &receipt,
        "native-processing",
        513,
    )
    .unwrap();
    let expected_assertion = execution.subject().clone();
    for position in 0..512 {
        writer
            .append_with_assertion_history(
                NativeRecord {
                    version: version.clone(),
                    relation: LineageRelationKind::ContentDependency,
                    execution: execution.clone(),
                    page: "page".into(),
                    position,
                    previous: None,
                    first_publication: false,
                },
                |_, _| Ok(None),
            )
            .unwrap();
    }
    let mut definition = version.definition().clone();
    definition.payload = serde_json::json!({"revision": 2});
    let version = AssertionSemanticVersion::new(definition).unwrap();
    let last_assertion = EvidenceRef::assertion(version.identity().clone()).unwrap();
    let execution = ExecutionEvidenceLink::new(
        last_assertion.clone(),
        execution.run_id(),
        execution.work_key(),
        execution.attempt().clone(),
        execution.verification().clone(),
    )
    .unwrap();
    writer
        .append_with_assertion_history(
            NativeRecord {
                version,
                relation: LineageRelationKind::ContentDependency,
                execution,
                page: "page".into(),
                position: 512,
                previous: None,
                first_publication: false,
            },
            |_, _| Ok(None),
        )
        .unwrap();
    let seal = writer.seal(&receipt, "native-processing").unwrap();
    let registration = Registration {
        intent: "dep-intent".into(),
        sequence: 7,
        seal: seal.clone(),
    };
    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let lookup = reader
        .prepare_lookup(std::slice::from_ref(&registration), &cancel)
        .unwrap();
    let subject_id = subject.canonical_id().unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let inspected = lookup
        .inspect_subject(&source.case_id, &source, &subject_id)
        .unwrap();
    assert!(
        persistence_fjall::instrumentation::snapshot().scan_calls > 0,
        "direct Fjall inspection scans the verified index"
    );
    persistence_fjall::instrumentation::disable();
    assert_eq!(inspected.matched_reference.as_ref(), Some(&subject));
    assert_eq!(inspected.outputs.len(), 2);
    assert_eq!(inspected.outputs[1].assertion, last_assertion);
    let out = &inspected.outputs[0];
    assert_eq!(out.assertion, expected_assertion);
    assert_eq!(out.subject, subject);
    assert_eq!(out.fixed_inputs, vec![file]);
    assert_eq!(out.relation, LineageRelationKind::ContentDependency);
    assert_eq!(out.ledger_sequence, 7);

    let store = super::super::open_store(dir.path(), false).unwrap();
    let key = index_key(&seal.storage_key, Index::BySubject, &subject_id, Some(1)).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(lookup
        .inspect_subject(&source.case_id, &source, &subject_id)
        .is_err());
}

#[test]
fn prepared_lookup_stays_cached_across_unrelated_archive_writer_appends_and_still_detects_tamper() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        ArtifactId, FileEntryId,
    };

    let build_entry = |source: &SourceRevisionRef,
                       generation: &GenerationRef,
                       receipt: &ReceiptRef,
                       logical_key: &str,
                       artifact_id: &str,
                       file_id: &str| {
        let file = EvidenceRef::file(generation.clone(), FileEntryId(file_id.into())).unwrap();
        let subject =
            EvidenceRef::artifact(generation.clone(), ArtifactId(artifact_id.into())).unwrap();
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id.clone(),
            logical_key: logical_key.into(),
            subject: subject.clone(),
            predicate: "native-parser-record".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![file.clone()],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({ "ok": true }),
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
        (file, subject, version, execution)
    };

    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "dep-src".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "c".repeat(64)).unwrap();
    let receipt1 = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "dep-rcpt-1",
    )
    .unwrap();
    let (file1, subject1, version1, execution1) =
        build_entry(&source, &generation, &receipt1, "dep-key-1", "art-1", "f-1");
    let version1_id = version1.identity().version_id().to_owned();
    let expected_assertion1 = execution1.subject().clone();
    let mut writer1 = super::super::ArchiveWriter::begin(
        dir.path(),
        &"d".repeat(64),
        0,
        &receipt1,
        "native-processing",
        1,
    )
    .unwrap();
    writer1
        .append_with_assertion_history(
            NativeRecord {
                version: version1,
                relation: LineageRelationKind::ContentDependency,
                execution: execution1,
                page: "page-1".into(),
                position: 0,
                previous: None,
                first_publication: false,
            },
            |_, _| Ok(None),
        )
        .unwrap();
    let seal1 = writer1.seal(&receipt1, "native-processing").unwrap();
    let reg1 = Registration {
        intent: "dep-intent-1".into(),
        sequence: 7,
        seal: seal1.clone(),
    };

    let reader = open(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let lookup = reader
        .prepare_lookup(std::slice::from_ref(&reg1), &cancel)
        .unwrap();
    let store = super::super::open_store(dir.path(), false).unwrap();
    let visible_before = store.database().visible_sequence();
    let meta_epoch_before = store.database().meta_mutation_epoch();

    let receipt2 = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "dep-rcpt-2",
    )
    .unwrap();
    let (_, _, version2, execution2) =
        build_entry(&source, &generation, &receipt2, "dep-key-2", "art-2", "f-2");
    let mut writer2 = super::super::ArchiveWriter::begin(
        dir.path(),
        &"e".repeat(64),
        1,
        &receipt2,
        "native-processing",
        1,
    )
    .unwrap();
    writer2
        .append_with_assertion_history(
            NativeRecord {
                version: version2,
                relation: LineageRelationKind::ContentDependency,
                execution: execution2,
                page: "page-2".into(),
                position: 0,
                previous: None,
                first_publication: false,
            },
            |_, _| Ok(None),
        )
        .unwrap();
    let _seal2 = writer2.seal(&receipt2, "native-processing").unwrap();
    assert!(store.database().visible_sequence() > visible_before);
    assert_eq!(store.database().meta_mutation_epoch(), meta_epoch_before);

    let subject1_id = subject1.canonical_id().unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let inspected = lookup
        .inspect_subject(&source.case_id, &source, &subject1_id)
        .unwrap();
    let looked_up = lookup.lookup_version(&version1_id).unwrap();
    assert!(persistence_fjall::instrumentation::snapshot().scan_calls > 0);
    persistence_fjall::instrumentation::disable();

    assert_eq!(inspected.matched_reference.as_ref(), Some(&subject1));
    assert_eq!(inspected.outputs.len(), 1);
    assert_eq!(inspected.outputs[0].assertion, expected_assertion1);
    assert_eq!(inspected.outputs[0].fixed_inputs, vec![file1]);
    let (seq, record) = looked_up.expect("cached version hit");
    assert_eq!(seq, 7);
    assert_eq!(record.version.identity().version_id(), version1_id);

    let subject_key =
        index_key(&seal1.storage_key, Index::BySubject, &subject1_id, Some(1)).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: subject_key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(store.database().meta_mutation_epoch() > meta_epoch_before);
    assert!(lookup
        .inspect_subject(&source.case_id, &source, &subject1_id)
        .is_err());

    let version_key = index_key(&seal1.storage_key, Index::Version, &version1_id, Some(1)).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: version_key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(lookup.lookup_version(&version1_id).is_err());
}

#[test]
fn prepared_lookup_serves_verified_small_archives_without_point_reads() {
    inspect_archive::<70>();
}

#[test]
fn prepared_lookup_resumes_across_windows_and_checks_every_batched_subject() {
    inspect_archive::<513>();
}

fn inspect_archive<const COUNT: usize>() {
    use domain::{
        evidence_lineage::{
            AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
            ExecutionEvidenceLink, GenerationRef, LineageRelationKind, ReceiptKind, ReceiptRef,
            VerificationClaim, VerificationKind,
        },
        structure::{SourceRevisionRef, StructureAttemptRef},
        ArtifactId, FileEntryId,
    };

    let dir = tempfile::tempdir().unwrap();
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "blk-src".into(),
        revision: 1,
    };
    let generation = GenerationRef::new(source.clone(), "a".repeat(64)).unwrap();
    let receipt = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        generation.clone(),
        "blk-rcpt",
    )
    .unwrap();
    let mut writer = super::super::ArchiveWriter::begin(
        dir.path(),
        &"b".repeat(64),
        0,
        &receipt,
        "native-processing",
        COUNT as u64,
    )
    .unwrap();
    let mut entries = Vec::with_capacity(COUNT);
    for i in 0..COUNT {
        let file = EvidenceRef::file(generation.clone(), FileEntryId(format!("f-{i}"))).unwrap();
        let subject =
            EvidenceRef::artifact(generation.clone(), ArtifactId(format!("art-{i}"))).unwrap();
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: source.case_id.clone(),
            logical_key: format!("blk-key-{i}"),
            subject: subject.clone(),
            predicate: "native-parser-record".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![file.clone()],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "test".into(),
            parser_id: "fixture".into(),
            parser_version: "1".into(),
            policy_version: "1".into(),
            payload: serde_json::json!({ "idx": i }),
        })
        .unwrap();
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
        let assertion = execution.subject().clone();
        writer
            .append_with_assertion_history(
                NativeRecord {
                    version,
                    relation: LineageRelationKind::ContentDependency,
                    execution,
                    page: "page".into(),
                    position: i as u32,
                    previous: None,
                    first_publication: false,
                },
                |_, _| Ok(None),
            )
            .unwrap();
        let subject_id = subject.canonical_id().unwrap();
        entries.push((subject, subject_id, version_id, file, assertion));
    }
    let cancel = AtomicBool::new(false);
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        writer.advance_seal(&cancelled, None),
        Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
    ));
    let mut sealing = 0;
    while !writer
        .advance_seal(&cancel, Some(std::time::Instant::now()))
        .unwrap()
    {
        sealing += 1;
        assert!(sealing < COUNT * 2);
    }
    assert!(sealing >= COUNT / 32);
    let seal = writer.seal(&receipt, "native-processing").unwrap();
    let mut replay = super::super::ArchiveWriter::begin(
        dir.path(),
        &seal.manifest,
        0,
        &receipt,
        "native-processing",
        COUNT as u64,
    )
    .unwrap();
    assert!(matches!(
        replay.advance_recovery(&cancelled, None),
        Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
    ));
    let mut recovery = 0;
    while !replay
        .advance_recovery(&cancel, Some(std::time::Instant::now()))
        .unwrap()
    {
        recovery += 1;
        assert!(recovery < COUNT * 2);
    }
    assert!(recovery >= sealing + COUNT / 32);
    drop(replay);
    let reg = Registration {
        intent: "blk-intent".into(),
        sequence: 11,
        seal: seal.clone(),
    };
    let reader = open(dir.path()).unwrap();
    let mut turns = 0;
    let mut registrations = Rc::new(vec![reg.clone()]);
    assert!(!reader
        .advance_lookup(&registrations, &cancel, std::time::Instant::now())
        .unwrap());
    Rc::make_mut(&mut registrations)[0].seal.root.push('x');
    assert!(matches!(
        reader.advance_lookup(&registrations, &cancel, std::time::Instant::now()),
        Err(Error::Conflict("archive seal"))
    ));
    Rc::make_mut(&mut registrations)[0] = reg.clone();
    while !reader
        .advance_lookup(&registrations, &cancel, std::time::Instant::now())
        .unwrap()
    {
        turns += 1;
        assert!(turns < COUNT, "stalled historical prefix");
    }
    assert!(turns >= COUNT / 32);
    let lookup = reader
        .prepare_lookup(std::slice::from_ref(&reg), &cancel)
        .unwrap();
    let (_, mut parents_by_id) = lookup
        .prepare_reference_lookup(&source, std::slice::from_ref(&reg), &cancel)
        .unwrap();
    let mut verification = reader.start_verification(&seal).unwrap();
    let mut verified = 0;
    let mut steps = 0;
    let spill = loop {
        let next = verification
            .advance(
                &cancel,
                Some(std::time::Instant::now()),
                &mut |parents| {
                    let ids = parents
                        .iter()
                        .map(|parent| parent.canonical_id())
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    let found = parents_by_id(&ids)?;
                    for &parent in parents {
                        assert_eq!(parent, &entries[verified].3);
                        verified += 1;
                    }
                    Ok(parents
                        .iter()
                        .map(|parent| found[parent.canonical_id_str()].matches(parent))
                        .collect())
                },
                &mut |subjects| {
                    let ids = subjects
                        .iter()
                        .map(|subject| subject.canonical_id().unwrap())
                        .collect::<Vec<_>>();
                    lookup.inspect_subjects(&source.case_id, &source, &ids)
                },
            )
            .unwrap();
        steps += 1;
        assert!(steps < COUNT);
        if let Some(spill) = next {
            break spill.processing.unwrap();
        }
    };
    assert!(steps > COUNT / 32);
    assert_eq!(verified, COUNT);
    let mut visited = 0;
    spill
        .visit_batches(&mut |rows| {
            for row in rows {
                let (subject, _, _, file, assertion) = &entries[visited];
                assert_eq!(row.subject, subject);
                assert_eq!(row.execution_subject, assertion);
                assert_eq!(row.fixed_inputs, std::slice::from_ref(file));
                assert_eq!(row.historical_parents, &[true]);
                let outputs = row.historical_outputs.unwrap();
                assert_eq!(outputs.len(), 1);
                assert_eq!(&outputs[0].assertion, assertion);
                assert_eq!(outputs[0].fixed_inputs, std::slice::from_ref(file));
                assert_eq!(outputs[0].ledger_sequence, reg.sequence);
                visited += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(visited, COUNT);
    assert!(lookup
        .scan(&reg, Index::Head, "blk-key-0", None, 2, false)
        .unwrap()
        .is_none());

    let all_ids: Vec<String> = entries.iter().map(|e| e.1.clone()).collect();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let batched = lookup
        .inspect_subjects(&source.case_id, &source, &all_ids)
        .unwrap();
    let files = entries
        .iter()
        .map(|entry| entry.3.canonical_id().unwrap())
        .collect::<Vec<_>>();
    let parents = parents_by_id(&files).unwrap();
    assert_eq!(parents.len(), COUNT);
    for (_, _, _, file, _) in &entries {
        assert!(parents[file.canonical_id_str()].matches(file));
    }
    let stats = persistence_fjall::instrumentation::snapshot();
    assert!(stats.scan_calls > 0);
    for ord in [1usize, 32, 33, 64, 65, 70] {
        let (_, _, version_id, _, _) = &entries[ord - 1];
        let (seq, rec) = lookup.lookup_version(version_id).unwrap().unwrap();
        assert_eq!(seq, 11);
        assert_eq!(rec.version.identity().version_id(), version_id);
    }
    let point_reads = persistence_fjall::instrumentation::snapshot().point_reads;
    persistence_fjall::instrumentation::disable();
    assert!(
        point_reads > 0,
        "direct Fjall reads verify inclusion proofs without SQLite replica"
    );
    assert_eq!(batched.len(), COUNT);
    for (subject, subject_id, _, file, assertion) in &entries {
        let inspected = batched.get(subject_id).expect("batched subject hit");
        assert_eq!(inspected.matched_reference.as_ref(), Some(subject));
        assert_eq!(inspected.outputs.len(), 1);
        assert_eq!(&inspected.outputs[0].assertion, assertion);
        assert_eq!(
            &inspected.outputs[0].fixed_inputs,
            std::slice::from_ref(file)
        );
    }

    let store = super::super::open_store(dir.path(), false).unwrap();
    let bad_key = index_key(&seal.storage_key, Index::BySubject, &entries[0].1, Some(1)).unwrap();
    store
        .database()
        .write_batch(
            &[persistence_fjall::WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: bad_key,
            }],
            persistence_fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(lookup
        .inspect_subjects(&source.case_id, &source, &all_ids[..1])
        .is_err());
    assert!(reader
        .prepare_lookup(std::slice::from_ref(&reg), &cancel)
        .is_err());
    assert!(reader
        .prepare_assertion_history(vec![reg], &cancel)
        .is_err());
}

#[test]
fn scope_key_encoder_matches_canonical_key_encoders_byte_for_byte() {
    let scope = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let encoder = super::super::writer::ScopeKeyEncoder::new(scope).unwrap();
    for ordinal in [0u64, 1, 42, u64::MAX] {
        assert_eq!(
            encoder.record_key(ordinal),
            record_key(scope, ordinal).unwrap()
        );
    }
    for (level, pos) in [(0u16, 0u64), (1, 17), (12, 9999)] {
        assert_eq!(
            encoder.node_key(level, pos),
            super::super::node_key(scope, level, pos).unwrap()
        );
    }
    for index in [
        Index::Version,
        Index::Head,
        Index::Reference,
        Index::Execution,
        Index::ByAssertion,
        Index::ByInput,
        Index::BySubject,
        Index::AnalysisObject,
    ] {
        for id in ["", "short", "evidence:with:colons/and/slashes"] {
            assert_eq!(
                encoder.index_key(index, id, 7).unwrap(),
                index_key(scope, index, id, Some(7)).unwrap()
            );
        }
    }
}
