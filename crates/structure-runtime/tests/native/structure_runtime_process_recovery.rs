use crate::{catalog_fixture, fixture, resource_admission_log, runs};

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, ActivityState, ConflictReason, RunOwner, StructureRequest,
    StructureSubmission, TargetFailure, TargetResult, TargetStatus,
};
use persistence_source::{store::PersistMode, test_fixtures as fjall_fixtures};
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use serde::{Deserialize, Serialize};
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::run_with_projection_lease;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeNamespaceResult;
use structure_runtime::structure_runtime::RuntimeStart;

#[derive(Serialize, Deserialize)]
struct Scenario {
    root: PathBuf,
    owner: RunOwner,
    request: StructureRequest,
    interrupted_view: String,
    namespace: bool,
}

#[derive(Serialize, Deserialize)]
struct Outcome {
    targets: Vec<TargetResult>,
    unavailable: BTreeMap<String, TargetFailure>,
    namespaces: Vec<NativeNamespaceResult>,
}

fn child(path: &Path, interruption: &str) -> std::process::ExitStatus {
    let _source_ownership =
        persistence_source::runtime::close_case_source_stores(path.parent().unwrap())
            .unwrap()
            .expect("the parent must release every source before the recovery child starts");
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "structure_runtime_process_recovery::run_persisted_runtime_in_a_separate_process",
            "--ignored",
            "--nocapture",
        ])
        .env("FORENSICS_RUNTIME_RECOVERY_SCENARIO", path)
        .env("FORENSICS_RUNTIME_RECOVERY_INTERRUPT", interruption)
        .status()
        .unwrap()
}

fn activities(scenario: &Scenario) -> Vec<RunActivity> {
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let repository = StructureRunRepo::new(&connection);
    let mut cursor = None;
    let mut records = Vec::new();
    loop {
        let page = repository
            .list_activities(
                &scenario.owner.key,
                &scenario.owner.attempt_id,
                RunPageRequest {
                    limit: 1,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        records.extend(page.entries);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return records;
        }
    }
}

fn assert_process_recovery(replace_parent: bool) {
    let fixture = fixture::Fixture::new();
    let first = fixture.source(
        "interrupted-parent",
        b"source bytes committed before process exit",
    );
    let independent_bytes = b"independent source completed after recovery";
    let other = fixture.source("independent-parent", independent_bytes);
    let mut request = fixture.request(vec![first.clone(), other]);
    request.resource_policy.cpu = 1;
    request.resource_policy.page_rows = 1;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "process-recovery",
        "attempt",
        "owner",
    );
    let scenario = Scenario {
        root: fixture.root.path().to_owned(),
        owner,
        request,
        interrupted_view: canonical_identity("registered-source-view-v1", &first).unwrap(),
        namespace: false,
    };
    let path = fixture.root.path().join("recovery-scenario.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(child(&path, "after-parent").code(), Some(73));
    let before = activities(&scenario);
    let interrupted = before
        .iter()
        .find(|entry| {
            entry.registration.definition["work"]["operationId"] == "complete-block-target"
                && entry.registration.definition["subject"]["selector"]["viewId"]
                    == scenario.interrupted_view
        })
        .unwrap();
    // The child exits before the dispatch transaction commits. All three
    // transitions and their events must be absent after reopening the case.
    assert_eq!(
        interrupted.registration.activity.state,
        ActivityState::Pending
    );
    let db = persistence_sqlite::CaseReadSession::open(&scenario.root.join("app.db")).unwrap();
    let events = StructureRunRepo::new(&db)
        .list_events(&scenario.owner.key, RunPageRequest::default())
        .unwrap();
    assert!(events.next_cursor.is_none());
    assert!(!events.entries.iter().any(|entry| matches!(
        &entry.event,
        persistence_sqlite::repositories::RunEvent::ActivityStateChanged { work_key, .. }
            if work_key == &interrupted.registration.activity.work_key
    )));
    drop(db);
    assert!(interrupted.registration.activity.output_receipt.is_none());
    assert!(interrupted.checkpoint.is_none());
    let parent = before
        .iter()
        .find(|entry| {
            entry.registration.definition["work"]["operationId"] == "verify-captured-range"
                && entry.registration.definition["subject"]["selector"]["viewId"]
                    == scenario.interrupted_view
        })
        .unwrap();
    assert_eq!(parent.registration.activity.state, ActivityState::Succeeded);
    let receipt_id = parent.registration.activity.output_receipt.clone().unwrap();
    if replace_parent {
        let revisions = SourceRevisionRepo::new(&fixture.connection);
        let (_, mut content) = revisions
            .current(&first.source.case_id, &first.source.source_id)
            .unwrap();
        content.metadata_identity = Some("acquisition revision changed between processes".into());
        content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
        revisions
            .bind(
                &first.source.case_id,
                &first.source.source_id,
                &content,
                true,
            )
            .unwrap();
    }
    assert!(child(&path, "none").success());
    let outcome: Outcome = serde_json::from_slice(
        &std::fs::read(fixture.root.path().join("recovery-outcome.json")).unwrap(),
    )
    .unwrap();
    let after = activities(&scenario);
    let saved_parent = after
        .iter()
        .find(|entry| entry.registration.activity.work_key == parent.registration.activity.work_key)
        .unwrap();
    assert_eq!(saved_parent.registration, parent.registration);
    let saved_child = after
        .iter()
        .find(|entry| {
            entry.registration.activity.work_key == interrupted.registration.activity.work_key
        })
        .unwrap();
    if replace_parent {
        assert_eq!(
            saved_child.registration.activity.state,
            ActivityState::Blocked
        );
        assert_eq!(
            saved_child.registration.activity.failure,
            Some(TargetFailure::RequiredDependencyFailed)
        );
        assert!(saved_child.registration.activity.output_receipt.is_none());
        assert_eq!(
            outcome.unavailable.values().next(),
            Some(&TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        );
    } else {
        assert_eq!(
            saved_child.registration.activity.state,
            ActivityState::Succeeded
        );
        assert_eq!(
            saved_child.registration.activity.output_receipt.as_ref(),
            Some(&receipt_id)
        );
        assert!(outcome.unavailable.is_empty());
    }
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let receipts = StructureReceiptRepo::new(&connection);
    assert!(outcome.targets.iter().filter(|target| target.status == TargetStatus::Verified).any(|target| {
        target.evidence_ids.iter().any(|id| {
            matches!(receipts.get_for_run(&scenario.owner, id).unwrap(),
                Some(StoredStructureReceipt::Range(receipt))
                    if receipt.output_sha256 == infrastructure::hashing::sha256_bytes(independent_bytes))
        })
    }));
}

#[test]
fn an_actual_process_exit_resumes_the_persisted_successor_with_its_original_parent_receipt() {
    assert_process_recovery(false);
}

#[test]
fn an_actual_process_exit_and_parent_replacement_block_the_successor_and_keep_independent_bytes() {
    assert_process_recovery(true);
}

#[test]
fn an_actual_process_exit_recovers_a_partially_published_canonical_output() {
    recover_partial_publication("projection");
}

#[test]
#[ignore = "exercises the full production projection lease"]
fn production_projection_lease_recovers_the_exact_committed_cursor() {
    recover_partial_publication("production-projection");
}

fn recover_partial_publication(interruption: &str) {
    let fixture = fixture::Fixture::new();
    let capture = fixture.source(
        "partial-publication",
        b"native output with multiple lineage facts",
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.resource_policy.cpu = 1;
    request.resource_policy.page_rows = 1;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "partial-publication",
        "attempt",
        "owner",
    );
    let scenario = Scenario {
        root: fixture.root.path().to_owned(),
        owner,
        request,
        interrupted_view: canonical_identity("registered-source-view-v1", &capture).unwrap(),
        namespace: false,
    };
    let path = scenario.root.join("partial-publication-scenario.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(child(&path, interruption).code(), Some(73));
    let repo = persistence_sqlite::repositories::EvidenceLineageRepo::new(&fixture.connection);
    let intent_id =
        persistence_sqlite::test_fixtures::running_projection_id(&fixture.connection).unwrap();
    let before = repo
        .projection_intent(&scenario.owner.key.case_id, &intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        before.projection,
        persistence_sqlite::repositories::NATIVE_EXECUTION_PROJECTION
    );
    assert!(before.progress.completed_items > 0);
    assert!(before.progress.cursor.is_some());
    assert!(child(&path, "none").success());
    let after = repo
        .projection_intent(&scenario.owner.key.case_id, &intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        after.state,
        persistence_sqlite::repositories::ProjectionState::Completed
    );
    assert!(after.progress.completed_items > before.progress.completed_items);
    assert_eq!(
        after.claim.unwrap().attempt_number,
        before.claim.unwrap().attempt_number + 1
    );
    assert!(after.progress.cursor.is_none());
    assert!(after.lease_until_ms.is_none());
}

#[test]
fn an_actual_running_read_recovers_its_definition_and_verifies_the_original_bytes() {
    assert_running_read_recovery(false);
}

#[test]
fn an_actual_running_read_rejects_a_saved_definition_change_before_recovery() {
    assert_running_read_recovery(true);
}

fn assert_running_read_recovery(change_definition: bool) {
    let fixture = fixture::Fixture::new();
    let bytes = vec![0x3f; 16 * 1024 * 1024];
    let capture = fixture.source("running-read", &bytes);
    let mut request = fixture.request(vec![capture.clone()]);
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    request.goals = [domain::structure::StructureGoal::RangeRead]
        .into_iter()
        .collect();
    request.targets = vec![domain::structure::TargetSelector::Block {
        view_id: view.clone(),
        range: domain::structure::ByteRange::new(0, bytes.len() as u64).unwrap(),
    }];
    let owner = runs::running(
        &fixture.connection,
        &request,
        "running-read",
        "attempt",
        "owner",
    );
    let scenario = Scenario {
        root: fixture.root.path().to_owned(),
        owner,
        request,
        interrupted_view: view,
        namespace: false,
    };
    let path = fixture.root.path().join("running-read-scenario.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(child(&path, "running").code(), Some(73));
    let before = activities(&scenario);
    assert_eq!(before.len(), 1);
    let running = &before[0];
    assert_eq!(running.registration.activity.state, ActivityState::Running);
    assert!(running.registration.activity.output_receipt.is_none());
    assert!(running.checkpoint.is_none());
    if change_definition {
        assert!(
            persistence_sqlite::test_fixtures::attempt_activity_target_size_change(
                &fixture.connection,
                &scenario.owner,
                &running.registration.activity.work_key
            )
            .is_err()
        );
        assert_eq!(
            activities(&scenario)[0].registration.activity,
            running.registration.activity
        );
        return;
    }
    assert!(child(&path, "none").success());
    let outcome: Outcome = serde_json::from_slice(
        &std::fs::read(scenario.root.join("recovery-outcome.json")).unwrap(),
    )
    .unwrap();
    assert!(outcome.unavailable.is_empty());
    assert_eq!(outcome.targets.len(), 1);
    assert_eq!(outcome.targets[0].status, TargetStatus::Verified);
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let receipt = StructureReceiptRepo::new(&connection)
        .get_for_run(
            &scenario.owner,
            outcome.targets[0].evidence_ids.first().unwrap(),
        )
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = receipt else {
        panic!("actual resumed read");
    };
    assert_eq!(receipt.bytes_verified, bytes.len() as u64);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&bytes)
    );
}

#[test]
fn an_actual_process_exit_reuses_the_synchronized_archive_without_publishing_it_twice() {
    assert_archive_recovery(None);
}

#[test]
fn an_actual_process_exit_rebuilds_an_archive_with_a_corrupt_preparation_marker() {
    assert_archive_recovery(Some("marker"));
}

#[test]
fn an_actual_process_exit_rebuilds_an_archive_with_a_missing_prepared_leaf() {
    assert_archive_recovery(Some("leaf"));
}

fn assert_archive_recovery(damage: Option<&str>) {
    use persistence_source::lineage_archive_inclusion_proof as inclusion_proof;
    use persistence_sqlite::{repositories::EvidenceLineageRepo, test_fixtures};

    let mut fixture = catalog_fixture::Fixture::new();
    let input = fixture.observed_directory_with_files(
        "archive-publication",
        &[("one.txt", b"first file"), ("two.txt", b"second file")],
    );
    let mut request = fixture.request(vec![input.capture]);
    request.resource_policy.page_rows = 1;
    let owner = fixture.running(&request, "archive-publication");
    let scenario = Scenario {
        root: fixture.root.path().to_owned(),
        owner,
        request,
        interrupted_view: String::new(),
        namespace: true,
    };
    let path = scenario.root.join("archive-recovery-scenario.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(child(&path, "archive-registration").code(), Some(73));
    let prepared_key = std::fs::read_to_string(scenario.root.join("prepared-archive-key")).unwrap();
    let repo = EvidenceLineageRepo::new(&fixture.connection);
    let case = &scenario.owner.key.case_id;
    assert!(repo.archives(case, i64::MAX as u64).unwrap().is_empty());
    let intent = test_fixtures::running_projection_id(&fixture.connection).unwrap();
    let before = repo.projection_intent(case, &intent).unwrap().unwrap();
    assert_eq!(before.progress.completed_items, 0);
    let prepared = read_prepared_seal(&scenario.root, &prepared_key);
    let registration = persistence_sqlite::repositories::LineageArchiveRegistration {
        seal: prepared.clone(),
        intent: intent.clone(),
        sequence: 0,
    };
    let original = inclusion_proof(&scenario.root, &registration, 1)
        .unwrap()
        .record;
    let identity = original.version.identity();
    if let Some(damage) = damage {
        let action = if damage == "marker" {
            use fjall_fixtures::{encode_key, KeyPart, KeyspaceName, WriteAction};
            WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: encode_key(
                    "lineage.prepared.v1",
                    &[
                        KeyPart::Text(prepared.manifest.clone()),
                        KeyPart::U64(prepared.prior_sequence),
                    ],
                )
                .unwrap(),
                value: b"{".to_vec(),
            }
        } else {
            delete_archive_leaf(&prepared, 1)
        };
        change_archive(&scenario.root, action);
    }
    assert!(persistence_source::runtime::close_source_store_at_path(
        &scenario.root.join("lineage.fjall"),
    )
    .unwrap()
    .is_some());

    // Advance the saved deadline without waiting five minutes for the crashed worker.
    test_fixtures::set_projection_lease(&fixture.connection, case, &intent, 1).unwrap();
    assert!(repo.version(case, identity.version_id()).unwrap().is_none());
    assert!(child(&path, "none").success());
    persistence_source::install_lineage_archive_reader();
    let archives = repo.archives(case, i64::MAX as u64).unwrap();
    let [registered] = archives.as_slice() else {
        panic!("expected one registered namespace archive");
    };
    assert_eq!(registered.intent, intent);
    assert_eq!(
        registered.seal.storage_key == prepared_key,
        damage.is_none()
    );
    assert!(registered.seal.count >= 2);
    assert_eq!(repo.verify_archives(case).unwrap(), registered.seal.count);
    use persistence_source::instrumentation;
    if damage.is_none() {
        instrumentation::enable();
        instrumentation::reset();
    }
    assert_eq!(
        repo.version(case, identity.version_id())
            .unwrap()
            .unwrap()
            .version,
        original.version
    );
    if damage.is_none() {
        let first_read = instrumentation::snapshot().point_reads;
        instrumentation::reset();
        assert!(repo.version(case, identity.version_id()).unwrap().is_some());
        let repeated_read = instrumentation::snapshot().point_reads;
        instrumentation::disable();
        assert_eq!(repeated_read, 0, "reuse immutable record and proof bytes");
        assert!(first_read > 1, "first lookup actually reads the proof");
    }
    let after = repo.projection_intent(case, &intent).unwrap().unwrap();
    assert_eq!(
        after.state,
        persistence_sqlite::repositories::ProjectionState::Completed
    );
    assert_eq!(
        after.claim.unwrap().attempt_number,
        before.claim.unwrap().attempt_number + 1
    );
    assert!(after.lease_until_ms.is_none());
    if damage.is_none() {
        assert_archive_version_chain(
            &scenario.root,
            &fixture.connection,
            case,
            &repo,
            registered,
            &original,
        );
        assert_noncanonical_archive_proof(&scenario.root, registered, &original);
        // Warm the proof cache in the current view, then change a raw sibling
        // node. A newer read view must not mask damaged proof data.
        assert!(repo.version(case, identity.version_id()).unwrap().is_some());
        use fjall_fixtures::{encode_key, KeyPart, KeyspaceName, WriteAction};
        change_archive(
            &scenario.root,
            WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: encode_key(
                    "lineage.merkle.v1",
                    &[
                        KeyPart::Text(registered.seal.storage_key.clone()),
                        KeyPart::U16(0),
                        KeyPart::U64(1),
                    ],
                )
                .unwrap(),
                value: vec![0; 32],
            },
        );
        assert!(matches!(
            repo.version(case, identity.version_id()),
            Err(
                persistence_sqlite::repositories::LineageRepoError::Conflict(
                    "archive inclusion proof"
                )
            )
        ));
    } else if damage == Some("leaf") {
        change_archive(&scenario.root, delete_archive_leaf(&registered.seal, 1));
        use persistence_sqlite::repositories::LineageRepoError;
        assert!(matches!(
            repo.version(case, identity.version_id()),
            Err(LineageRepoError::Conflict(_))
        ));
        assert!(matches!(
            repo.verify_archives(case),
            Err(LineageRepoError::Conflict(_))
        ));
    }
}

fn assert_archive_version_chain(
    root: &Path,
    connection: &persistence_sqlite::CaseWriteSession,
    case: &str,
    repo: &persistence_sqlite::repositories::EvidenceLineageRepo<'_, persistence_sqlite::ReadWrite>,
    prior: &persistence_sqlite::repositories::LineageArchiveRegistration,
    original: &persistence_sqlite::repositories::LineageArchiveRecord,
) {
    use domain::evidence_lineage::{
        AssertionSemanticVersion, EvidenceRef, ExecutionEvidenceLink, LineageRelationKind,
    };
    use persistence_source::{lineage_archive_inclusion_proof as inclusion_proof, ArchiveWriter};
    use persistence_sqlite::repositories::{
        LineageArchiveIndex as Index, LineageArchiveRecord as NativeRecord,
        LineageArchiveRegistration as Registration,
    };

    let receipt = original.execution.verification().receipt();
    let manifest = "01".repeat(32);
    let count = 513;
    let begin = || {
        ArchiveWriter::begin(
            root,
            &manifest,
            prior.sequence,
            receipt,
            &prior.seal.kind,
            count,
        )
        .unwrap()
    };
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        connection,
        case,
        1024,
        1024 * 1024,
    )
    .unwrap();
    let mut indexed = session
        .prepare_assertion_history(
            connection,
            vec![prior.clone()],
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
    let original_id = original.version.identity();
    for (index, key) in [
        (Index::Head, original_id.logical_key()),
        (Index::Version, original_id.version_id()),
    ] {
        let exact = persistence_sqlite::test_fixtures::archive_lookup(
            repo,
            std::slice::from_ref(prior),
            index,
            key,
        )
        .unwrap()
        .unwrap()
        .1;
        assert_eq!(
            indexed(index, key).unwrap().unwrap().identity,
            *exact.version.identity()
        );
    }
    use persistence_source::instrumentation;
    instrumentation::enable();
    instrumentation::reset();
    for _ in 0..1024 {
        assert!(indexed(Index::Head, "absent-from-history")
            .unwrap()
            .is_none());
        assert!(indexed(Index::Version, "absent-from-history")
            .unwrap()
            .is_none());
    }
    let misses = instrumentation::snapshot();
    instrumentation::disable();
    assert_eq!(misses.scan_calls, 0);
    assert_eq!(misses.point_reads, 0);
    let indexed = std::cell::RefCell::new(indexed);
    let history = |index, key: &str| (indexed.borrow_mut())(index, key);
    let build = |version: AssertionSemanticVersion, position, page: &str| {
        let execution = ExecutionEvidenceLink::new(
            EvidenceRef::assertion(version.identity().clone()).unwrap(),
            original.execution.run_id(),
            original.execution.work_key(),
            original.execution.attempt().clone(),
            original.execution.verification().clone(),
        )
        .unwrap();
        NativeRecord {
            version,
            relation: original.relation,
            execution,
            page: page.to_owned(),
            position,
            previous: None,
            first_publication: false,
        }
    };
    let changed = |observation: &str| {
        let mut definition = original.version.definition().clone();
        definition.payload = serde_json::json!({"observation":observation});
        AssertionSemanticVersion::new(definition).unwrap()
    };
    let v2 = changed("second observation");
    let v3 = changed("third observation");
    let replacement = changed("replacement observation");
    let filler = inclusion_proof(root, prior, 2).unwrap().record;
    assert_ne!(
        original.version.identity().logical_key(),
        filler.version.identity().logical_key()
    );
    let write = |writer: &mut ArchiveWriter, last: &AssertionSemanticVersion| {
        writer
            .append_with_assertion_history(build(v2.clone(), 0, "page-one"), history)
            .unwrap();
        for ordinal in 2..count - 1 {
            writer
                .append_with_assertion_history(
                    NativeRecord {
                        version: filler.version.clone(),
                        relation: filler.relation,
                        execution: filler.execution.clone(),
                        page: "page-one".to_owned(),
                        position: ordinal as u32,
                        previous: None,
                        first_publication: false,
                    },
                    history,
                )
                .unwrap();
        }
        writer.complete_page().unwrap();
        writer
            .append_with_assertion_history(build(last.clone(), 0, "page-two"), history)
            .unwrap();
        let mut conflicting = build(v2.clone(), 1, "page-two");
        conflicting.relation = if original.relation == LineageRelationKind::Conflict {
            LineageRelationKind::Observation
        } else {
            LineageRelationKind::Conflict
        };
        assert!(matches!(
            writer.append_with_assertion_history(conflicting, history),
            Err(persistence_sqlite::repositories::LineageRepoError::Conflict(_))
        ));
        writer
            .append_with_assertion_history(build(last.clone(), 1, "page-two"), history)
            .unwrap();
    };

    let mut writer = begin();
    write(&mut writer, &v3);
    let first = Registration {
        seal: writer.seal(receipt, &prior.seal.kind).unwrap(),
        sequence: prior.sequence + 1,
        intent: "version-chain".into(),
    };
    let at = |entry, ordinal| inclusion_proof(root, entry, ordinal).unwrap().record;
    assert_eq!(
        at(&first, 1).previous.as_ref(),
        Some(original.version.identity())
    );
    assert!(at(&first, 1).first_publication);
    assert!(!at(&first, count - 2).first_publication);
    let key = original.version.identity().logical_key();
    let (_, head) = persistence_sqlite::test_fixtures::archive_lookup(
        repo,
        &[prior.clone(), first.clone()],
        Index::Head,
        key,
    )
    .unwrap()
    .unwrap();
    assert_eq!(head.version, v3);
    assert_eq!(head.position, 1);

    // Warm two archives of the same source, then alternate hits and misses.
    // The newer archive is probed first, but only the older one has original_id.
    let lookup = |id| {
        persistence_sqlite::test_fixtures::archive_lookup(
            repo,
            &[prior.clone(), first.clone()],
            Index::Version,
            id,
        )
        .unwrap()
        .unwrap()
        .1
    };
    let old_id = original.version.identity().version_id();
    let new_id = v2.identity().version_id();
    assert_eq!(lookup(old_id).version, original.version);
    assert_eq!(lookup(new_id).version, v2);
    instrumentation::enable();
    instrumentation::reset();
    for _ in 0..4 {
        assert_eq!(lookup(old_id).version, original.version);
        assert_eq!(lookup(new_id).version, v2);
    }
    let repeated = instrumentation::snapshot();
    instrumentation::disable();
    assert_eq!(repeated.point_reads, 0);

    assert_eq!(at(&first, count - 1).previous.as_ref(), Some(v2.identity()));
    assert_ne!(head.execution.id(), at(&first, 1).execution.id());
    let duplicate = at(&first, count);
    assert_eq!(duplicate.version, v3);
    assert!(!duplicate.first_publication);
    assert!(!duplicate.head_changed());

    let mut replay = begin();
    write(&mut replay, &replacement);
    let rebuilt = Registration {
        seal: replay.seal(receipt, &prior.seal.kind).unwrap(),
        ..first.clone()
    };
    assert_ne!(rebuilt.seal.storage_key, first.seal.storage_key);
    assert_eq!(at(&rebuilt, 1), at(&first, 1));
    assert_eq!(at(&rebuilt, count).version, replacement);
    assert_eq!(at(&first, count).version, v3);
}

fn assert_noncanonical_archive_proof(
    root: &Path,
    prior: &persistence_sqlite::repositories::LineageArchiveRegistration,
    original: &persistence_sqlite::repositories::LineageArchiveRecord,
) {
    use fjall_fixtures::{KeyspaceName, WriteAction};
    use persistence_source::lineage_archive_inclusion_proof as inclusion_proof;
    use sha2::{Digest, Sha256};

    let mut entry = prior.clone();
    entry.seal.count = 1;
    entry.seal.storage_key = "ab".repeat(32);
    let encoded = serde_json::to_vec_pretty(original).unwrap();
    // One leaf is the complete tree, including the exact whitespace of its stored JSON.
    entry.seal.root = hex::encode(
        Sha256::new()
            .chain_update(b"meow.lineage.leaf.v1\0")
            .chain_update(entry.seal.manifest.as_bytes())
            .chain_update(1u64.to_be_bytes())
            .chain_update((encoded.len() as u64).to_be_bytes())
            .chain_update(&encoded)
            .finalize(),
    );
    for (ordinal, value) in [(0, serde_json::to_vec(&entry.seal).unwrap()), (1, encoded)] {
        change_archive(
            root,
            WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: archive_record_key(&entry.seal.storage_key, ordinal),
                value,
            },
        );
    }
    let proof = inclusion_proof(root, &entry, 1).unwrap();
    assert_eq!(&proof.record, original);
    let mut proof: persistence_source::InclusionProof =
        serde_json::from_slice(&serde_json::to_vec(&proof).unwrap()).unwrap();
    proof.verify(&entry.seal).unwrap();
    proof.record.position += 1;
    assert!(proof.verify(&entry.seal).is_err());
}

fn archive_record_key(scope: &str, ordinal: u64) -> Vec<u8> {
    use fjall_fixtures::{encode_key, KeyPart};
    encode_key(
        "lineage.record.v1",
        &[KeyPart::Text(scope.to_owned()), KeyPart::U64(ordinal)],
    )
    .unwrap()
}

fn read_prepared_seal(root: &Path, scope: &str) -> persistence_sqlite::repositories::ArchiveSeal {
    let store =
        persistence_source::runtime::open_source_store_at_path(root.join("lineage.fjall")).unwrap();
    let bytes = store
        .database()
        .read_snapshot()
        .get(
            fjall_fixtures::KeyspaceName::Meta,
            &archive_record_key(scope, 0),
        )
        .unwrap()
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn delete_archive_leaf(
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    ordinal: u64,
) -> fjall_fixtures::WriteAction {
    fjall_fixtures::WriteAction::Delete {
        keyspace: fjall_fixtures::KeyspaceName::Meta,
        key: archive_record_key(&seal.storage_key, ordinal),
    }
}

fn change_archive(root: &Path, action: fjall_fixtures::WriteAction) {
    let store =
        persistence_source::runtime::open_source_store_at_path(root.join("lineage.fjall")).unwrap();
    store
        .database()
        .write_batch(&[action], PersistMode::SyncAll)
        .unwrap();
}

#[test]
fn an_actual_process_exit_resumes_namespace_pages_from_the_original_previous_receipt() {
    let mut fixture = catalog_fixture::Fixture::new();
    let names = (0..257)
        .map(|index| format!("evidence-{index:04}.txt"))
        .collect::<Vec<_>>();
    let files = names
        .iter()
        .map(|name| (name.as_str(), b"actual acquired file".as_slice()))
        .collect::<Vec<_>>();
    let input = fixture.observed_directory_with_files("namespace-process", &files);
    let mut request = fixture.request(vec![input.capture]);
    request.resource_policy.page_rows = 8;
    let owner = fixture.running(&request, "namespace-process");
    let scenario = Scenario {
        root: fixture.root.path().to_owned(),
        owner,
        request,
        interrupted_view: String::new(),
        namespace: true,
    };
    let path = scenario.root.join("namespace-process-scenario.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(child(&path, "namespace").code(), Some(73));
    let checkpoint = namespace_checkpoint(&fixture.connection, &scenario.owner).unwrap();
    let (saved_page, saved_ordinal, saved_receipt) = (
        checkpoint.next_page,
        checkpoint.next_ordinal,
        checkpoint.output_receipt.unwrap(),
    );
    assert!(saved_page >= 4 && saved_ordinal < 257);
    assert!(child(&path, "none").success());
    let outcome: Outcome = serde_json::from_slice(
        &std::fs::read(scenario.root.join("recovery-outcome.json")).unwrap(),
    )
    .unwrap();
    let [result] = outcome.namespaces.as_slice() else {
        panic!("one actual namespace");
    };
    assert!(result.checkpoint.eof);
    assert!(result.checkpoint.next_page > saved_page);
    assert!(result.checkpoint.next_ordinal >= 257);
    assert!(result.coverage.pages.is_empty());
    let mut pages = result.pages(&scenario.root, &fixture.cancel).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    let mut retained_previous = false;
    while let Some(page) = pages.next_page().unwrap() {
        retained_previous |= page.reference.receipt_id == saved_receipt;
        for entry in page.page.entries {
            if entry.is_file() {
                assert!(seen.insert(entry.name));
            }
        }
    }
    pages.finish().unwrap();
    assert!(retained_previous);
    assert_eq!(seen, names.into_iter().collect());
}

fn interrupt_running_read(scenario: &Scenario, namespace: bool) {
    let root = scenario.root.clone();
    let owner = scenario.owner.clone();
    std::thread::spawn(move || {
        let connection = persistence_sqlite::CaseReadSession::open(&root.join("app.db")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            let running: bool = if namespace {
                namespace_checkpoint(&connection, &owner)
                    .is_some_and(|checkpoint| checkpoint.next_page >= 4 && !checkpoint.eof)
            } else {
                persistence_sqlite::test_fixtures::has_running_activity(
                    &connection,
                    &owner.key.case_id,
                    &owner.activity_run_id().unwrap(),
                )
                .unwrap()
            };
            if running {
                std::process::exit(73);
            }
            std::thread::park_timeout(std::time::Duration::from_millis(1));
        }
        panic!("the production read did not enter its persisted Running state");
    });
}

fn namespace_checkpoint(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    owner: &RunOwner,
) -> Option<persistence_sqlite::repositories::NamespaceCheckpointRecord> {
    let run = owner.activity_run_id().unwrap();
    let target = persistence_sqlite::test_fixtures::namespace_checkpoint_target(
        connection,
        &owner.key.case_id,
        &run,
    )
    .unwrap();
    target.and_then(|target| {
        persistence_sqlite::repositories::StructureNamespaceCheckpointRepo::new(connection)
            .get(&owner.key.case_id, &run, &target)
            .unwrap()
    })
}

#[test]
#[ignore = "launched by the process recovery acceptance cases"]
fn run_persisted_runtime_in_a_separate_process() {
    resource_admission_log::init();
    let path = PathBuf::from(std::env::var_os("FORENSICS_RUNTIME_RECOVERY_SCENARIO").unwrap());
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let interruption = std::env::var("FORENSICS_RUNTIME_RECOVERY_INTERRUPT").unwrap();
    if interruption == "after-parent" {
        persistence_sqlite::test_fixtures::exit_after_parent_commit(
            &connection,
            &scenario.interrupted_view,
            73,
        )
        .unwrap();
    } else if interruption == "archive-registration" {
        let path = scenario.root.join("prepared-archive-key");
        persistence_sqlite::test_fixtures::before_archive_registration(&connection, move |key| {
            std::fs::write(&path, key).unwrap();
            std::process::exit(73);
        })
        .unwrap();
    } else if matches!(
        interruption.as_str(),
        "projection" | "production-projection"
    ) {
        persistence_sqlite::test_fixtures::exit_before_projection_completion(&connection, 73)
            .unwrap();
    } else if interruption == "running" || interruption == "namespace" {
        interrupt_running_read(&scenario, interruption == "namespace");
    } else {
        assert_eq!(interruption, "none");
    }
    let registry = if scenario.namespace {
        let mut registry = ExecutableRegistry::new(8).unwrap();
        register_published_catalog(&mut registry).unwrap();
        registry
    } else {
        registered_registry().unwrap()
    };
    let scope = source_scope_id(&scenario.request).unwrap();
    let seeds = scenario
        .request
        .source_scope
        .iter()
        .map(|capture| {
            if scenario.namespace {
                published_source_seed(&connection, capture, &scope).unwrap()
            } else {
                registered_source_seed(&connection, capture, &scope).unwrap()
            }
        })
        .collect();
    let submission = StructureSubmission::from_registered(&scenario.request).unwrap();
    let lease = if interruption == "projection" {
        std::num::NonZeroU32::new(2_000).unwrap()
    } else {
        persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS
    };
    let report = run_with_projection_lease(
        RuntimeStart {
            connection: &mut connection,
            case_root: &scenario.root,
            request: &scenario.request,
            submission: &submission,
            registry: &registry,
            owner: &scenario.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
        lease,
    )
    .unwrap_or_else(|error| {
        let owner_running = StructureRunRepo::new(&connection).owner_is_running(&scenario.owner);
        let projection_lease =
            persistence_sqlite::test_fixtures::running_projection_lease(&connection);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis());
        panic!(
            "runtime recovery failed: {error:?}; interruption={interruption}, \
             owner_running={owner_running:?}, running_projection_lease_ms_and_pages=\
             {projection_lease:?}, now_ms={now_ms:?}"
        );
    });
    let outcome = Outcome {
        targets: report.target_results,
        unavailable: report.unavailable_activities,
        namespaces: report
            .native_results
            .into_values()
            .filter_map(|native| match native {
                NativeActivityResult::Namespace(result) => Some(result),
                _ => None,
            })
            .collect(),
    };
    std::fs::write(
        scenario.root.join("recovery-outcome.json"),
        serde_json::to_vec(&outcome).unwrap(),
    )
    .unwrap();
}
