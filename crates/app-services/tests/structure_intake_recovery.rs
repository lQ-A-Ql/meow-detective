use persistence_source::repositories::SourceMetaRepo;
#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;
#[path = "../../structure-runtime/tests/support/structure_runtime_request.rs"]
mod runtime_request;

use std::sync::{atomic::AtomicBool, Arc};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    AcquisitionId, ActivityState, BootstrapActivityDefinition, ConflictReason, RunOwner, RunState,
    StructureBootstrapResult, StructureBootstrapSourceKind, StructureInputRef, StructureIntakeRef,
    StructureSubmission, TargetFailure,
};
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_runtime::SourcePublicationLease;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::freeze_structure_intake;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::scan_structure_intake;
use structure_runtime::intake::CapturedStructureIntake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::intake::StructureIntakeScan;
use structure_runtime::intake::StructureIntakeServiceError;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::runs::STRUCTURE_ENGINE_VERSION;
use structure_runtime::runs::STRUCTURE_RUN_POLICY;

use fixture::Fixture;

struct Recovery {
    fixture: Fixture,
    owner: RunOwner,
    definitions: Vec<BootstrapActivityDefinition>,
}

impl Recovery {
    fn new() -> Self {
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
            .collect::<Vec<_>>();
        let submission = StructureSubmission {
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
        let definitions = submission
            .inputs
            .iter()
            .enumerate()
            .map(|(index, input)| {
                let StructureInputRef::Intake { intake } = input else {
                    unreachable!()
                };
                let path = fixture.root.path().join(format!("source-{index}.raw"));
                std::fs::write(
                    &path,
                    format!("actual source number {index} for interrupted recovery"),
                )
                .unwrap();
                let definition = prepare_structure_intake(PrepareStructureIntake {
                    connection: &mut fixture.connection,
                    active_case_id: &fixture.case_id,
                    submission: &submission,
                    input: intake,
                    source_kind: StructureBootstrapSourceKind::RawFile,
                    source_path: &path,
                })
                .unwrap();
                BootstrapActivityDefinition::new(
                    definition,
                    STRUCTURE_ENGINE_VERSION,
                    STRUCTURE_RUN_POLICY,
                    Default::default(),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let owner = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            "recover-interrupted-intake",
            None,
        )
        .unwrap()
        .run
        .registration
        .owner;
        let runs = StructureRunRepo::new(&fixture.connection);
        runs.transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        runs.register_bootstrap_activities(&owner, &definitions)
            .unwrap();
        start(&fixture, &owner, &definitions[0]);
        Self {
            fixture,
            owner,
            definitions,
        }
    }

    fn execution<'a>(
        &'a mut self,
        owner: &'a RunOwner,
        index: usize,
        cancel: &'a AtomicBool,
    ) -> StructureIntakeExecution<'a> {
        StructureIntakeExecution {
            connection: &mut self.fixture.connection,
            case_root: self.fixture.root.path(),
            active_case_id: &self.fixture.case_id,
            definition: &self.definitions[index].bootstrap,
            owner_id: &owner.owner_id,
            cancel,
            deadline_unix_ms: None,
            validate_publication: None,
        }
    }

    fn scan(&mut self, owner: &RunOwner, index: usize) -> CapturedStructureIntake {
        match scan_structure_intake(self.execution(owner, index, &AtomicBool::new(false))).unwrap()
        {
            StructureIntakeScan::Captured(captured) => *captured,
            StructureIntakeScan::Complete(_) => {
                panic!("source scan must return actual captured bytes")
            }
        }
    }

    fn retry(&self) -> RunOwner {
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
        next
    }
}

fn start(fixture: &Fixture, owner: &RunOwner, definition: &BootstrapActivityDefinition) {
    let work_key = definition.key().unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        StructureRunRepo::new(&fixture.connection)
            .transition_activity(
                owner,
                RunActivityUpdate {
                    work_key: &work_key,
                    expected,
                    next,
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
    }
}

#[test]
fn interrupted_real_scan_retries_with_a_new_owner_and_independent_input_completes() {
    let mut recovery = Recovery::new();
    let old_captured = recovery.scan(&recovery.owner.clone(), 0);
    let next = recovery.retry();
    let result = execute_structure_run(StructureRunExecution {
        connection: &mut recovery.fixture.connection,
        case_root: recovery.fixture.root.path(),
        active_case_id: &recovery.fixture.case_id,
        owner: &next,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(result, RunState::Succeeded);
    assert!(matches!(
        freeze_structure_intake(
            recovery.execution(&recovery.owner.clone(), 0, &AtomicBool::new(false)),
            old_captured,
        ),
        Err(StructureIntakeServiceError::LostOwner)
    ));
    for definition in &recovery.definitions {
        let intake = &definition.bootstrap.input;
        let stored = StructureIntakeRepo::new(&recovery.fixture.connection)
            .find(&intake.case_id, &intake.ticket_id)
            .unwrap()
            .unwrap();
        assert_eq!(stored.state, StructureIntakeState::Observed);
        assert_eq!(stored.owner_id.as_deref(), Some(next.owner_id.as_str()));
        let record = StructureRunInputRepo::new(&recovery.fixture.connection)
            .find(&next, &intake.ticket_id)
            .unwrap()
            .unwrap();
        assert_eq!(record.intake_owner_id, next.owner_id);
        let StructureBootstrapResult::Observed { receipt } = record.result else {
            unreachable!()
        };
        receipt.validate().unwrap();
        assert_eq!(receipt.owner_id, next.owner_id);
        assert!(receipt.capture.source.revision > 0);
        assert_eq!(receipt.content.acquisition_id, intake.acquisition_id);
        assert!(receipt.content.logical_sha256.is_none());
        assert!(receipt.content.container_sha256.is_none());
    }
}

#[test]
fn recovery_cas_revokes_old_source_leases_and_new_scan_uses_actual_authorization() {
    let mut recovery = Recovery::new();
    let old_captured = recovery.scan(&recovery.owner.clone(), 0);
    let input = recovery.definitions[0].bootstrap.input.clone();
    let factory = evidence_access::source_runtime::open_factory(
        &recovery.fixture.root.path().join("source-0.raw"),
        &domain::DataSourceKind::Raw,
    )
    .unwrap();
    let old_lease = SourcePublicationLease::acquire(&input.case_id, &input.source_id, factory);
    assert!(old_lease.validate().is_ok());
    let next = recovery.retry();
    let runs = StructureRunRepo::new(&recovery.fixture.connection);
    runs.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(&next, &recovery.definitions)
        .unwrap();
    start(&recovery.fixture, &next, &recovery.definitions[0]);
    let cancel = AtomicBool::new(false);
    assert!(StructureIntakeRepo::new(&recovery.fixture.connection)
        .recover_pending_for_run(&next, &recovery.definitions[0])
        .unwrap());
    assert!(old_lease.validate().is_err());
    assert!(!StructureIntakeRepo::new(&recovery.fixture.connection)
        .recover_pending_for_run(&next, &recovery.definitions[0])
        .unwrap());
    assert!(matches!(
        freeze_structure_intake(
            recovery.execution(&recovery.owner.clone(), 0, &cancel),
            old_captured,
        ),
        Err(StructureIntakeServiceError::LostOwner)
    ));
    let captured = recovery.scan(&next, 0);
    let result = freeze_structure_intake(recovery.execution(&next, 0, &cancel), captured).unwrap();
    let StructureBootstrapResult::Observed { receipt } = result else {
        unreachable!()
    };
    receipt.validate().unwrap();
    let (content, content_permit) = evidence_access::source_runtime::load_registered_content(
        &recovery.fixture.connection,
        recovery.fixture.root.path(),
        &receipt.capture.source,
    )
    .unwrap();
    content.validate_snapshot(&cancel).unwrap();
    assert_eq!(
        receipt.content.metadata_identity.as_deref(),
        Some(content.metadata_identity().as_str())
    );
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    assert_eq!(
        receipt.content.logical_size,
        std::fs::metadata(recovery.fixture.root.path().join("source-0.raw"))
            .unwrap()
            .len()
    );
    drop(content_permit);
    let control = persistence_source::SourceReadSession::open_registered(
        &recovery.fixture.connection,
        recovery.fixture.root.path(),
        &domain::DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    let json = SourceMetaRepo::new(&control)
        .read("structure-bootstrap:definition:v1")
        .unwrap()
        .unwrap();
    let definition: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(definition.get("ownerId").is_none());
    assert_eq!(
        definition["locator"]["definition"],
        serde_json::to_value(&receipt.definition).unwrap()
    );
}

#[test]
fn changed_input_after_recovery_is_reported_and_an_independent_ticket_is_observed() {
    let mut recovery = Recovery::new();
    drop(recovery.scan(&recovery.owner.clone(), 0));
    let next = recovery.retry();
    let runs = StructureRunRepo::new(&recovery.fixture.connection);
    runs.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(&next, &recovery.definitions)
        .unwrap();
    start(&recovery.fixture, &next, &recovery.definitions[0]);
    let cancel = AtomicBool::new(false);
    assert!(StructureIntakeRepo::new(&recovery.fixture.connection)
        .recover_pending_for_run(&next, &recovery.definitions[0])
        .unwrap());
    std::fs::write(
        recovery.fixture.root.path().join("source-0.raw"),
        b"evidence content changed after interrupted scan",
    )
    .unwrap();
    let result = execute_structure_intake(recovery.execution(&next, 0, &cancel)).unwrap();
    assert!(matches!(
        result,
        StructureBootstrapResult::Failed {
            failure: TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged
            },
            ..
        }
    ));
    start(&recovery.fixture, &next, &recovery.definitions[1]);
    let independent = execute_structure_intake(recovery.execution(&next, 1, &cancel)).unwrap();
    let StructureBootstrapResult::Observed { receipt } = independent else {
        panic!("the independent ticket must retain its observation");
    };
    receipt.validate().unwrap();
    assert_eq!(
        receipt.capture.source.source_id,
        recovery.definitions[1].bootstrap.input.source_id
    );
    assert_eq!(receipt.owner_id, next.owner_id);
}
