#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::sync::{atomic::AtomicBool, Arc};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    AcquisitionId, ByteRange, ConflictReason, RunState, SourceRevisionContent, StructureInputRef,
    StructureIntakeRef, StructureSubmission, TargetFailure, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_intake_repo::{StructureIntakeRecord, StructureIntakeRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

#[test]
fn an_actual_probe_open_failure_is_persisted_as_partial_with_an_independent_range() {
    use domain::structure::{
        ActivityState, StructureGoal, StructureImportAnalysisMode, StructureImportOptions,
        StructureSourceImportOptions,
    };
    use persistence_sqlite::repositories::job_repo::JobRepo;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let fixture = Fixture::new();
    let source = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/raw/tiny.raw"),
    )
    .unwrap();
    let unavailable = fixture.source("probe-unavailable", &source);
    let readable = fixture.source("probe-readable", &source);
    fixture
        .connection
        .execute(
            "UPDATE data_sources SET platform='linux' WHERE id IN (?1,?2)",
            [&unavailable.source.source_id, &readable.source.source_id],
        )
        .unwrap();
    let mut request = fixture.request(vec![unavailable.clone(), readable.clone()]);
    request.goals.insert(StructureGoal::RangeRead);
    let scope = source_scope_id(&request).unwrap();
    request.targets = request
        .source_scope
        .iter()
        .map(|capture| TargetSelector::Block {
            view_id: registered_source_seed(&fixture.connection, capture, &scope)
                .unwrap()
                .capability
                .view_id,
            range: ByteRange::new(0, 16).unwrap(),
        })
        .collect();
    let mut submission = StructureSubmission::from_registered(&request).unwrap();
    submission.import_options = Some(StructureImportOptions {
        sources: request
            .source_scope
            .iter()
            .map(|capture| StructureSourceImportOptions {
                source_id: capture.source.source_id.clone(),
                source_kind: domain::DataSourceKind::Raw,
                platform: domain::DataSourcePlatform::Linux,
                profile: None,
                import_set: None,
            })
            .collect(),
        analysis_mode: StructureImportAnalysisMode::MetadataOnly,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
    });
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "structure_run")
        .unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "actual-probe-io",
        Some(job.0),
    )
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let path = fixture.root.path().join("probe-unavailable.raw");
    fixture
        .connection
        .create_scalar_function(
            "remove_selected_probe_input",
            0,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |_| {
                std::fs::remove_file(&path).unwrap();
                observed.fetch_add(1, Ordering::AcqRel);
                Ok(0i64)
            },
        )
        .unwrap();
    fixture.connection.execute_batch("CREATE TEMP TABLE selected_input_removed(value INTEGER);
        CREATE TEMP TRIGGER remove_probe_before_open
        AFTER UPDATE OF state ON structure_activities WHEN NEW.state='running'
        AND NOT EXISTS(SELECT 1 FROM selected_input_removed)
        AND EXISTS(SELECT 1 FROM structure_run_activity_definitions WHERE work_key=NEW.work_key
            AND (json_extract(definition_json,'$.subject.capture.source.sourceId')='probe-unavailable'
                OR json_extract(definition_json,'$.parameters.source.sourceId')='probe-unavailable'))
        BEGIN INSERT INTO selected_input_removed VALUES(1); SELECT remove_selected_probe_input(); END;").unwrap();
    let owner = &creation.run.registration.owner;
    let state = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert_eq!(state, RunState::Partial);
    let repository = StructureRunRepo::new(&fixture.connection);
    let targets = repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(targets
        .entries
        .iter()
        .any(|target| target.status == TargetStatus::Failed
            && target.error == Some(TargetFailure::IoUnavailable)));
    let verified = targets
        .entries
        .iter()
        .find(|target| target.target_id == request.targets[1].identity().unwrap())
        .unwrap();
    assert_eq!(verified.status, TargetStatus::Verified);
    let receipt =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &fixture.connection,
        )
        .get_for_run(owner, verified.evidence_ids.iter().next().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = receipt
    else {
        panic!("independent source receipt");
    };
    assert_eq!(receipt.bytes_verified, 16);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&source[..16])
    );
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(activities
        .entries
        .iter()
        .any(
            |activity| activity.registration.activity.state == ActivityState::Failed
                && activity.registration.activity.failure == Some(TargetFailure::IoUnavailable)
        ));
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
}

#[test]
fn a_replaced_revision_is_conflicted_while_replay_and_an_independent_target_remain_valid() {
    let fixture = Fixture::new();
    let changed = fixture.source("replaced", b"captured original");
    let request = fixture.request(vec![
        changed.clone(),
        fixture.source("independent", b"read this independent source"),
    ]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "replaced-source",
        None,
    )
    .unwrap();
    let path = fixture.root.path().join("replaced.raw");
    std::fs::write(&path, b"replacement input").unwrap();
    let observed = evidence_access::source_runtime::content::capture(
        &path,
        &domain::DataSourceKind::Raw,
        &AtomicBool::new(false),
    )
    .unwrap();
    let current = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &fixture.case_id.0,
            &changed.source.source_id,
            &SourceRevisionContent::observed(
                changed.acquisition_id,
                observed.logical_size,
                Some(observed.metadata_identity()),
            ),
            true,
        )
        .unwrap();
    assert!(current.revision > changed.source.revision);
    let replay = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "replaced-source",
        None,
    )
    .unwrap();
    assert!(!replay.created);
    assert_eq!(replay.run, creation.run);
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    let changed = targets
        .entries
        .iter()
        .find(|target| target.status == TargetStatus::Conflicted)
        .unwrap();
    assert_eq!(
        changed.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert_eq!(
        targets
            .entries
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
}

#[test]
fn unreadable_input_has_a_failed_target_and_independent_actual_bytes_are_published() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("unavailable", b"unavailable input"),
        fixture.source("readable", b"independent real evidence"),
    ]);
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "independent-failure",
        None,
    )
    .unwrap();
    std::fs::remove_file(fixture.root.path().join("unavailable.raw")).unwrap();
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let owner = &creation.run.registration.owner;
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    assert_eq!(
        targets
            .entries
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
    let failed = targets
        .entries
        .iter()
        .find(|target| target.status == TargetStatus::Failed)
        .unwrap();
    assert_eq!(failed.error, Some(TargetFailure::IoUnavailable));
    assert!(failed.evidence_ids.is_empty());
}

#[test]
fn automatic_inventory_target_and_explicit_target_share_one_persisted_outcome() {
    let fixture = Fixture::new();
    let selected = fixture.source("selected", b"selected source");
    let unreadable = fixture.source("unavailable", b"missing source");
    let mut request = fixture.request(vec![selected.clone(), unreadable]);
    let seed = registered_source_seed(
        &fixture.connection,
        &selected,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets.push(TargetSelector::Block {
        view_id: seed.capability.view_id,
        range: ByteRange::new(0, 4).unwrap(),
    });
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "automatic-inventory",
        None,
    )
    .unwrap();
    std::fs::remove_file(fixture.root.path().join("unavailable.raw")).unwrap();
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(creation.run.key())
            .unwrap()
            .unwrap()
            .state,
        RunState::Succeeded
    );
}

#[test]
fn queued_pending_and_failed_intakes_can_be_cancelled_without_opening_sources() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("template", b"template bytes")]);
    for failed in [false, true] {
        let ticket = StructureIntakeRef {
            case_id: fixture.case_id.0.clone(),
            ticket_id: format!("ticket-{failed}"),
            source_id: format!("pending-{failed}"),
            acquisition_id: AcquisitionId::new(format!("acquisition-{failed}")).unwrap(),
        };
        let mut submission = StructureSubmission::from_registered(&request).unwrap();
        submission.inputs = vec![StructureInputRef::Intake {
            intake: ticket.clone(),
        }];
        let intakes = StructureIntakeRepo::new(&fixture.connection);
        intakes
            .insert_pending(
                &StructureIntakeRecord::pending(
                    ticket.clone(),
                    submission.fingerprint().unwrap(),
                    serde_json::json!({"kind":"raw","authorization":"pending"}).to_string(),
                )
                .unwrap(),
            )
            .unwrap();
        if failed {
            assert!(intakes
                .claim(&ticket.case_id, &ticket.ticket_id, "freeze-owner")
                .unwrap());
            intakes
                .fail(
                    &ticket.case_id,
                    &ticket.ticket_id,
                    "freeze-owner",
                    &TargetFailure::IoUnavailable,
                )
                .unwrap();
        }
        let creation = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            &format!("cancel-{failed}"),
            None,
        )
        .unwrap();
        assert_eq!(
            execute_structure_run(StructureRunExecution {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner: &creation.run.registration.owner,
                cancel: &Arc::new(AtomicBool::new(true)),
                capabilities: &StructureRunCapabilityPort::ordinary(),
            })
            .unwrap(),
            RunState::Cancelled
        );
    }
}
