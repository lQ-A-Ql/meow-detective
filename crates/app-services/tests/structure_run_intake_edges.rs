#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;
#[path = "../../structure-runtime/tests/support/structure_runtime_request.rs"]
mod runtime_request;

use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    AcquisitionId, ActivityState, BootstrapActivityDefinition, ConflictReason, RunOwner, RunState,
    SourceRevisionContent, StructureBootstrapResult, StructureBootstrapSourceKind,
    StructureInputRef, StructureIntakeRef, StructureSubmission, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::runs::STRUCTURE_ENGINE_VERSION;
use structure_runtime::runs::STRUCTURE_RUN_POLICY;

use fixture::Fixture;

struct IntakeRun {
    fixture: Fixture,
    owner: RunOwner,
    definitions: Vec<BootstrapActivityDefinition>,
    paths: Vec<PathBuf>,
}

impl IntakeRun {
    fn new(first: &[u8]) -> Self {
        let mut fixture = Fixture::new();
        let options = fixture.request(vec![]);
        let inputs = (0..2)
            .map(|index| StructureInputRef::Intake {
                intake: StructureIntakeRef {
                    case_id: fixture.case_id.0.clone(),
                    ticket_id: format!("ticket-{index}"),
                    source_id: format!("source-{index}"),
                    acquisition_id: AcquisitionId::new(format!("acquisition-{index}")).unwrap(),
                },
            })
            .collect();
        let mut submission = StructureSubmission {
            case_id: fixture.case_id.0.clone(),
            inputs,
            targets: vec![],
            version_selection: options.version_selection,
            goals: options.goals,
            analysis_profiles: options.analysis_profiles,
            resource_policy: options.resource_policy,
            adapter_hints: options.adapter_hints,
            import_options: None,
        };
        submission.resource_policy.cpu = 1;
        submission.resource_policy.readers = 1;
        let mut paths = Vec::new();
        let definitions = [first, b"independent real RAW evidence".as_slice()]
            .into_iter()
            .enumerate()
            .map(|(index, bytes)| {
                let path = fixture.root.path().join(format!("source-{index}.raw"));
                std::fs::write(&path, bytes).unwrap();
                let StructureInputRef::Intake { intake } = &submission.inputs[index] else {
                    unreachable!()
                };
                let definition = prepare_structure_intake(PrepareStructureIntake {
                    connection: &mut fixture.connection,
                    active_case_id: &fixture.case_id,
                    submission: &submission,
                    input: intake,
                    source_kind: StructureBootstrapSourceKind::RawFile,
                    source_path: &path,
                })
                .unwrap();
                paths.push(path);
                BootstrapActivityDefinition::new(
                    definition,
                    STRUCTURE_ENGINE_VERSION,
                    STRUCTURE_RUN_POLICY,
                    Default::default(),
                )
                .unwrap()
            })
            .collect();
        let owner = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            "actual-intake-edge",
            None,
        )
        .unwrap()
        .run
        .registration
        .owner;
        Self {
            fixture,
            owner,
            definitions,
            paths,
        }
    }

    fn observe_first_and_interrupt(&mut self) -> (RunOwner, StructureBootstrapResult) {
        let runs = StructureRunRepo::new(&self.fixture.connection);
        runs.transition(&self.owner, RunState::Queued, RunState::Running)
            .unwrap();
        runs.register_bootstrap_activities(&self.owner, &self.definitions)
            .unwrap();
        let key = self.definitions[0].key().unwrap();
        for (expected, next) in [
            (ActivityState::Pending, ActivityState::Ready),
            (ActivityState::Ready, ActivityState::Admitted),
            (ActivityState::Admitted, ActivityState::Running),
        ] {
            runs.transition_activity(
                &self.owner,
                RunActivityUpdate {
                    work_key: &key,
                    expected,
                    next,
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
        }
        let result = execute_structure_intake(StructureIntakeExecution {
            connection: &mut self.fixture.connection,
            case_root: self.fixture.root.path(),
            active_case_id: &self.fixture.case_id,
            definition: &self.definitions[0].bootstrap,
            owner_id: &self.owner.owner_id,
            cancel: &AtomicBool::new(false),
            deadline_unix_ms: None,
            validate_publication: None,
        })
        .unwrap();
        assert!(matches!(result, StructureBootstrapResult::Observed { .. }));
        let runs = StructureRunRepo::new(&self.fixture.connection);
        runs.transition(&self.owner, RunState::Running, RunState::Interrupted)
            .unwrap();
        let next = RunOwner {
            key: self.owner.key.clone(),
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner_id: uuid::Uuid::new_v4().to_string(),
        };
        runs.retry(&self.owner, RunState::Interrupted, &next)
            .unwrap();
        (next, result)
    }

    fn execute(&mut self, owner: &RunOwner) -> RunState {
        execute_structure_run(StructureRunExecution {
            connection: &mut self.fixture.connection,
            case_root: self.fixture.root.path(),
            active_case_id: &self.fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap()
    }

    fn assert_partial_history(
        &mut self,
        owner: &RunOwner,
        observed: &StructureBootstrapResult,
        failure: TargetFailure,
    ) {
        assert_eq!(self.execute(owner), RunState::Partial);
        let inputs = StructureRunInputRepo::new(&self.fixture.connection);
        assert_eq!(
            inputs.find(owner, "ticket-0").unwrap().unwrap().result,
            *observed
        );
        assert_eq!(
            inputs.current_attempt_statistics(owner).unwrap().observed,
            2
        );
        let targets = StructureRunRepo::new(&self.fixture.connection)
            .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap();
        assert_eq!(targets.entries.len(), 2);
        assert_eq!(
            targets
                .entries
                .iter()
                .filter(|result| result.status == TargetStatus::Verified)
                .count(),
            1
        );
        assert_eq!(
            targets
                .entries
                .iter()
                .find_map(|result| result.error.as_ref()),
            Some(&failure)
        );
    }
}

#[test]
fn zero_length_raw_and_nonempty_raw_complete_in_the_same_run_with_actual_receipts() {
    let mut run = IntakeRun::new(b"");
    assert_eq!(run.execute(&run.owner.clone()), RunState::Succeeded);
    let first = StructureRunInputRepo::new(&run.fixture.connection)
        .find(&run.owner, "ticket-0")
        .unwrap()
        .unwrap();
    let StructureBootstrapResult::Observed { receipt } = first.result else {
        unreachable!()
    };
    let (content, _permit) = evidence_access::source_runtime::load_registered_content(
        &run.fixture.connection,
        run.fixture.root.path(),
        &receipt.capture.source,
    )
    .unwrap();
    assert_eq!(
        receipt.content,
        SourceRevisionContent::observed(
            receipt.capture.acquisition_id.clone(),
            0,
            Some(content.metadata_identity()),
        )
    );
    let targets = StructureRunRepo::new(&run.fixture.connection)
        .list_targets(
            &run.owner.key,
            &run.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    assert!(targets
        .entries
        .iter()
        .all(|result| result.status == TargetStatus::Verified && !result.evidence_ids.is_empty()));
    let receipts =
        persistence_sqlite::repositories::StructureReceiptRepo::new(&run.fixture.connection);
    for target in targets.entries {
        let stored = receipts
            .get_for_run(&run.owner, target.evidence_ids.first().unwrap())
            .unwrap()
            .unwrap();
        let persistence_sqlite::repositories::StoredStructureReceipt::Range(verified) = stored
        else {
            panic!("an actual RAW target must retain a range receipt");
        };
        if verified.source_revision == receipt.capture.source {
            assert_eq!(verified.bytes_verified, 0);
            assert_eq!(
                verified.output_sha256,
                infrastructure::hashing::sha256_bytes(b"")
            );
            assert!(verified.native_trace.is_none());
        } else {
            assert!(verified.bytes_verified > 0);
            assert!(verified.native_trace.is_some());
        }
    }
}

#[test]
fn unavailable_historical_observed_input_keeps_its_receipt_and_independent_target() {
    let mut run = IntakeRun::new(b"actual historical bytes");
    let (next, observed) = run.observe_first_and_interrupt();
    std::fs::remove_file(&run.paths[0]).unwrap();
    run.assert_partial_history(&next, &observed, TargetFailure::IoUnavailable);
}

#[test]
fn unavailable_zero_length_observed_input_has_an_explicit_failed_target() {
    let mut run = IntakeRun::new(b"");
    let (next, observed) = run.observe_first_and_interrupt();
    std::fs::remove_file(&run.paths[0]).unwrap();
    run.assert_partial_history(&next, &observed, TargetFailure::IoUnavailable);
}

#[test]
fn replaced_current_revision_preserves_observed_history_and_reports_input_conflict() {
    let mut run = IntakeRun::new(b"original historical bytes");
    let (next, observed) = run.observe_first_and_interrupt();
    let StructureBootstrapResult::Observed { receipt } = &observed else {
        unreachable!()
    };
    std::fs::write(
        &run.paths[0],
        b"replacement evidence with a new real revision",
    )
    .unwrap();
    let factory =
        evidence_access::source_runtime::open_factory(&run.paths[0], &domain::DataSourceKind::Raw)
            .unwrap();
    let content = evidence_access::source_runtime::capture_source_content_factory(
        &run.paths[0],
        &domain::DataSourceKind::Raw,
        &factory,
        &AtomicBool::new(false),
    )
    .unwrap();
    let reference = SourceRevisionRepo::new(&run.fixture.connection)
        .bind(
            &receipt.capture.source.case_id,
            &receipt.capture.source.source_id,
            &SourceRevisionContent::observed(
                receipt.capture.acquisition_id.clone(),
                content.logical_size,
                Some(content.metadata_identity()),
            ),
            true,
        )
        .unwrap();
    assert!(reference.revision > receipt.capture.source.revision);
    let control = persistence_source::SourceWriteSession::open_or_create(
        run.fixture.root.path(),
        &domain::DataSourceId(reference.source_id.clone()),
    )
    .unwrap();
    evidence_access::source_runtime::persist_registered_content(&control, &reference, &content)
        .unwrap();
    run.assert_partial_history(
        &next,
        &observed,
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
}
