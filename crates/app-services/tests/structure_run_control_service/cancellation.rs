use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use domain::structure::{
    ByteRangeSet, ReadDemand, ReadIntent, ReadVerification, StructureAttemptRef, StructureInputRef,
};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use source_kernel::source_runtime::VerificationBatch;
use source_kernel::task_runtime::TaskScope;

use super::*;

#[test]
fn target_cancel_returns_with_its_saved_intent_while_an_independent_read_task_remains_active() {
    let fixture = Fixture::new();
    let request = submission(&fixture, true);
    let submission = &request.submission;
    let target_id = submission.targets[0].identity().unwrap();
    let independent_id = submission.targets[1].identity().unwrap();
    let StructureInputRef::Registered { capture } = &submission.inputs[0] else {
        unreachable!()
    };
    let capture = capture.clone();
    let independent = submission.targets[1].clone();
    let policy = submission.resource_policy.clone();
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let run = record(&active, &planned.reference.run_id);
    let owner = run.registration.owner.clone();
    let job = domain::JobId(run.registration.job_id.clone().unwrap());
    let database = active.db_path();
    let root = active.case_root.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let worker_job = job.clone();
    let worker_owner = owner.clone();
    let (started, observed) = mpsc::channel();
    let (release, released) = mpsc::channel();
    tasks
        .spawn_scoped(
            job.0.clone(),
            TaskScope::case(&active.meta.id.0, &job.0),
            Arc::clone(&cancel),
            move || {
                let connection = persistence_sqlite::CaseWriteSession::open_existing(&database)
                    .map_err(|error| error.to_string())?;
                if !JobRepo::new(&connection)
                    .start(&worker_job)
                    .map_err(|error| error.to_string())?
                {
                    return Err("Independent reader job was not pending".into());
                }
                StructureRunRepo::new(&connection)
                    .transition(&worker_owner, RunState::Queued, RunState::Running)
                    .map_err(|error| error.to_string())?;
                let TargetSelector::Block { range, .. } = independent else {
                    unreachable!()
                };
                let batch = VerificationBatch::new(Some(StructureAttemptRef {
                    attempt_id: worker_owner.attempt_id,
                    owner: worker_owner.owner_id,
                }))
                .map_err(|error| error.to_string())?;
                let demand = ReadDemand::new(
                    capture.source.clone(),
                    format!(
                        "source-revision:{}:{}",
                        capture.source.source_id, capture.source.revision
                    ),
                    ReadIntent::ContentRead,
                    ByteRangeSet::new(33, [range]).map_err(|error| error.to_string())?,
                    policy.priority,
                    None,
                    true,
                    vec![independent_id],
                    ReadVerification::ContentDigest,
                )
                .map_err(|error| error.to_string())?;
                let proof = verify_registered_access(
                    &connection,
                    &root,
                    RegisteredAccessRequest {
                        demand,
                        file_id: None,
                    },
                    &batch,
                    "registered-source/2",
                    None,
                    false,
                    &worker_cancel,
                )
                .map_err(|error| error.to_string())?;
                started
                    .send(proof.receipt().output_sha256.clone())
                    .map_err(|error| error.to_string())?;
                released
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|error| error.to_string())?;
                proof.validate().map_err(|error| error.to_string())?;
                if worker_cancel.load(Ordering::Acquire) {
                    return Err("Independent reader received a run cancellation".into());
                }
                Ok(())
            },
        )
        .unwrap();
    let independent_digest = observed.recv_timeout(Duration::from_secs(5)).unwrap();
    let response = service.cancel(
        &active,
        &CancelRunRequest {
            case_id: fixture.case_id.0.clone(),
            run_id: planned.reference.run_id.clone(),
            scope: RunScope::Targets {
                target_ids: vec![target_id.clone()],
            },
        },
    );
    let remained_active = tasks.is_running(&job.0);
    release.send(()).unwrap();
    assert_eq!(
        tasks.wait_task(&job.0, Duration::from_secs(5)),
        Some(Ok(()))
    );
    assert_eq!(
        independent_digest,
        infrastructure::hashing::sha256_bytes(b"al s")
    );
    let response = response.unwrap();
    assert_eq!(response.reference.state, RunState::Running);
    assert!(remained_active);
    assert!(!cancel.load(Ordering::Acquire));
    let connection = active.write_session().unwrap();
    assert_eq!(
        StructureRunControlRepo::new(&*connection)
            .snapshot(&owner)
            .unwrap()
            .cancellation,
        Some(RunControlScope::Targets {
            target_ids: std::collections::BTreeSet::from([target_id])
        })
    );
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "running"
    );
}
