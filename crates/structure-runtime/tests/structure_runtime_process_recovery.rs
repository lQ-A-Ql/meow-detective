#[path = "support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "support/native_catalog_runtime_observed.rs"]
mod catalog_observed;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_run.rs"]
mod runs;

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
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunActivity, RunPageRequest, StructureRunRepo},
};
use serde::{Deserialize, Serialize};
use structure_runtime::structure_runtime::{
    native_catalog::{published_source_seed, register_published_catalog, NativeNamespaceResult},
    registered_registry, registered_source_seed, run, source_scope_id, ExecutableRegistry,
    NativeActivityResult, RuntimeStart,
};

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
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "run_persisted_runtime_in_a_separate_process",
            "--ignored",
            "--nocapture",
        ])
        .env("FORENSICS_RUNTIME_RECOVERY_SCENARIO", path)
        .env("FORENSICS_RUNTIME_RECOVERY_INTERRUPT", interruption)
        .status()
        .unwrap()
}

fn activities(scenario: &Scenario) -> Vec<RunActivity> {
    let connection = persistence_sqlite::open_existing(&scenario.root.join("app.db")).unwrap();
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
    assert_eq!(
        interrupted.registration.activity.state,
        ActivityState::Admitted
    );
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
    let connection = persistence_sqlite::open_existing(&scenario.root.join("app.db")).unwrap();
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
        assert!(fixture
            .connection
            .execute(
                "UPDATE structure_run_activity_definitions
             SET definition_json=json_set(definition_json,'$.parameters.targetSize',1)
             WHERE case_id=?1 AND run_id=?2 AND work_key=?3",
                rusqlite::params![
                    scenario.owner.key.case_id,
                    scenario.owner.key.run_id,
                    running.registration.activity.work_key
                ],
            )
            .is_err());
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
    let connection = persistence_sqlite::open_existing(&scenario.root.join("app.db")).unwrap();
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
fn an_actual_process_exit_resumes_namespace_pages_from_the_original_previous_receipt() {
    let fixture = catalog_fixture::Fixture::new();
    let names = (0..257)
        .map(|index| format!("evidence-{index:04}.txt"))
        .collect::<Vec<_>>();
    let files = names
        .iter()
        .map(|name| (name.as_str(), b"actual acquired file".as_slice()))
        .collect::<Vec<_>>();
    let input = fixture.observed_directory_with_files("namespace-process", &files);
    let closed = persistence_source::runtime::close_source_store(
        fixture.root.path(),
        &input.capture.source.source_id,
    )
    .unwrap()
    .unwrap();
    drop(closed);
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
        let connection =
            persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < deadline {
            let running: bool = if namespace {
                namespace_checkpoint(&connection, &owner)
                    .is_some_and(|checkpoint| checkpoint.next_page >= 4 && !checkpoint.eof)
            } else {
                connection
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM structure_activities
                 WHERE case_id=?1 AND run_id=?2 AND state='running')",
                        rusqlite::params![owner.key.case_id, owner.activity_run_id().unwrap()],
                        |row| row.get(0),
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
    connection: &rusqlite::Connection,
    owner: &RunOwner,
) -> Option<persistence_sqlite::repositories::structure_namespace_checkpoint_repo::NamespaceCheckpointRecord>{
    use rusqlite::OptionalExtension;
    let run = owner.activity_run_id().unwrap();
    let target: Option<String> = connection
        .query_row(
            "SELECT target_id FROM structure_namespace_checkpoints WHERE case_id=?1 AND run_id=?2",
            rusqlite::params![owner.key.case_id, run],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    target.and_then(|target| {
        persistence_sqlite::repositories::structure_namespace_checkpoint_repo::StructureNamespaceCheckpointRepo::new(connection)
            .get(&owner.key.case_id, &run, &target).unwrap()
    })
}

#[test]
#[ignore = "launched by the process recovery acceptance cases"]
fn run_persisted_runtime_in_a_separate_process() {
    let path = PathBuf::from(std::env::var_os("FORENSICS_RUNTIME_RECOVERY_SCENARIO").unwrap());
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let connection = persistence_sqlite::open_existing(&scenario.root.join("app.db")).unwrap();
    let interruption = std::env::var("FORENSICS_RUNTIME_RECOVERY_INTERRUPT").unwrap();
    if interruption == "after-parent" {
        connection
            .create_scalar_function(
                "interrupt_runtime_process",
                0,
                rusqlite::functions::FunctionFlags::SQLITE_UTF8,
                |_| -> rusqlite::Result<i64> { std::process::exit(73) },
            )
            .unwrap();
        connection.execute_batch(
            "CREATE TEMP TABLE interrupted_runtime_view(view_id TEXT NOT NULL);
             CREATE TEMP TRIGGER interrupt_after_parent_commit
             AFTER INSERT ON structure_run_events
             WHEN json_extract(NEW.event_json,'$.kind')='activity_state_changed'
                AND json_extract(NEW.event_json,'$.state')='running'
                AND EXISTS(
                    SELECT 1 FROM structure_run_activity_definitions AS definition
                    WHERE definition.case_id=NEW.case_id AND definition.run_id=NEW.run_id
                        AND definition.work_key=NEW.work_key
                        AND json_extract(definition.definition_json,'$.work.operationId')='complete-block-target'
                        AND json_extract(definition.definition_json,'$.subject.selector.viewId')=
                            (SELECT view_id FROM interrupted_runtime_view)
                )
             BEGIN SELECT interrupt_runtime_process(); END;",
        ).unwrap();
        connection
            .execute(
                "INSERT INTO interrupted_runtime_view VALUES (?1)",
                [&scenario.interrupted_view],
            )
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
    let report = run(
        RuntimeStart {
            connection: &connection,
            case_root: &scenario.root,
            request: &scenario.request,
            submission: &submission,
            registry: &registry,
            owner: &scenario.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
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
use structure_runtime;
