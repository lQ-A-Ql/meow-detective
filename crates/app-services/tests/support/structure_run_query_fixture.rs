use persistence_sqlite::CaseReadAccess;
use std::{collections::BTreeSet, path::PathBuf};

use chrono::Utc;
use domain::structure_query::RunPageRequest;
use domain::{
    structure::{
        canonical_identity_digest, ActivityState, ByteCoverage, ByteRange, CapabilityKind,
        EvidenceRequirement, OrderingRequirement, RunKey, RunOwner, RunRequestEnvelope, RunState,
        StructureStage, TargetCoverage, TargetFailure, TargetResult, TargetSelector, TargetStatus,
        WorkIdentity,
    },
    CaseId, CaseMeta,
};
use persistence_sqlite::repositories::RunActivityRegistration;
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::RunCheckpoint;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteAccess;
use persistence_sqlite::CaseWriteSession;
use source_kernel::source_db::ActiveCase;
use structure_runtime::structure_runtime::{ActivityDefinition, ActivitySubject};

pub const PRIVATE_LOCATOR: &str = r"D:\private-evidence\user-secrets\disk.E01";
pub const PRIVATE_PASSWORD: &str = "query-fixture-only-secret";
pub const LARGE_START: u64 = 9_007_199_254_740_993;

pub struct Fixture {
    pub active: ActiveCase,
    pub owner: RunOwner,
    directory: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/structure-run-query");
        std::fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let conn = CaseWriteSession::open_or_create(&directory.path().join("app.db")).unwrap();
        conn.run_migrations().unwrap();
        for id in ["case-a", "case-b"] {
            persistence_sqlite::repositories::CaseRepo::new(&conn)
                .create(&meta(id))
                .unwrap();
        }
        let owner = create_run(&conn, "case-a", "run-a");
        let active = ActiveCase::new(meta("case-a"), directory.path().to_owned(), conn);
        Self {
            active,
            owner,
            directory,
        }
    }

    pub fn db<T>(&self, action: impl FnOnce(&CaseWriteSession) -> T) -> T {
        let connection = self.active.write_session().unwrap();
        action(&connection)
    }

    pub fn readonly(&self, case_id: &str) -> ActiveCase {
        let connection =
            CaseWriteSession::open_existing(&self.directory.path().join("app.db")).unwrap();
        ActiveCase::new(meta(case_id), self.directory.path().to_owned(), connection)
    }

    pub fn add_target(&self, id: &str) {
        self.db(|conn| {
            StructureRunRepo::new(conn)
                .record_target(&self.owner, &missing_target(id))
                .unwrap();
        });
    }

    pub fn add_activity(&self, view: &str, dependencies: BTreeSet<String>) -> String {
        let registration = activity(&self.owner, view, dependencies);
        let key = registration.activity.work_key.clone();
        self.db(|conn| {
            StructureRunRepo::new(conn)
                .register_activities(&self.owner, &[registration])
                .unwrap();
        });
        key
    }

    pub fn activity_state(&self, key: &str, expected: ActivityState, next: ActivityState) {
        let failure = TargetFailure::IoUnavailable;
        self.db(|conn| {
            StructureRunRepo::new(conn)
                .transition_activity(
                    &self.owner,
                    RunActivityUpdate {
                        work_key: key,
                        expected,
                        next,
                        receipt: None,
                        failure: next.is_terminal().then_some(&failure),
                    },
                )
                .unwrap();
        });
    }

    pub fn checkpoint(&self, work_key: &str) {
        self.db(|conn| {
            StructureRunRepo::new(conn)
                .save_checkpoint(
                    &self.owner,
                    work_key,
                    &RunCheckpoint {
                        checkpoint_id: "checkpoint-a".into(),
                        payload: serde_json::json!({
                            "locator": PRIVATE_LOCATOR,
                            "password": PRIVATE_PASSWORD,
                            "value": u64::MAX,
                        }),
                    },
                )
                .unwrap();
        });
    }

    pub fn retry(&self) -> RunOwner {
        let next = RunOwner {
            key: self.owner.key.clone(),
            attempt_id: "attempt-b".into(),
            owner_id: "owner-b".into(),
        };
        self.db(|conn| {
            let repo = StructureRunRepo::new(conn);
            repo.transition(&self.owner, RunState::Running, RunState::Interrupted)
                .unwrap();
            repo.retry(&self.owner, RunState::Interrupted, &next)
                .unwrap();
        });
        next
    }
}

fn meta(id: &str) -> CaseMeta {
    CaseMeta {
        id: CaseId(id.into()),
        name: id.into(),
        number: None,
        examiner: None,
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

pub fn create_run(conn: &(impl CaseWriteAccess + ?Sized), case_id: &str, run_id: &str) -> RunOwner {
    let owner = RunOwner {
        key: RunKey {
            case_id: case_id.into(),
            run_id: run_id.into(),
        },
        attempt_id: format!("attempt-{case_id}-{run_id}"),
        owner_id: format!("owner-{case_id}-{run_id}"),
    };
    let payload = serde_json::json!({
        "caseId": case_id,
        "targets": [],
        "locator": PRIVATE_LOCATOR,
        "password": PRIVATE_PASSWORD,
        "logicalSize": u64::MAX,
    });
    let registration = RunRegistration {
        owner: owner.clone(),
        client_request_key: format!("client-{case_id}-{run_id}"),
        request: RunRequestEnvelope::from_json(
            "structure-query-storage-fixture-v1",
            canonical_identity_digest("structure-query-storage-fixture-v1", &payload).unwrap(),
            &serde_json::to_string(&payload).unwrap(),
        )
        .unwrap(),
        engine_version: "structure-query-fixture-v1".into(),
        policy_version: "structure-query-policy-v1".into(),
        job_id: None,
    };
    let repo = StructureRunRepo::new(conn);
    repo.create(&registration).unwrap();
    repo.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    owner
}

pub fn request(limit: u16) -> RunPageRequest {
    RunPageRequest {
        case_id: "case-a".into(),
        run_id: "run-a".into(),
        cursor: None,
        limit,
        page_bytes: 1024 * 1024,
    }
}

pub fn coverage() -> TargetCoverage {
    TargetCoverage::Bytes(ByteCoverage {
        target_size: u64::MAX,
        requested: vec![ByteRange::new(LARGE_START, 4096).unwrap()],
        verified: vec![],
        native_holes: vec![],
        unknown: vec![ByteRange::new(LARGE_START, 4096).unwrap()],
        unreadable: vec![],
    })
}

pub fn missing_target(id: &str) -> TargetResult {
    TargetResult {
        target_id: id.into(),
        status: TargetStatus::NeedsEvidence,
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        coverage: coverage(),
        evidence_ids: BTreeSet::new(),
        error: Some(TargetFailure::MissingEvidence {
            requirement: EvidenceRequirement::ReferencedContent,
        }),
    }
}

pub fn activity(
    owner: &RunOwner,
    view: &str,
    dependencies: BTreeSet<String>,
) -> RunActivityRegistration {
    let target = TargetSelector::Block {
        view_id: view.into(),
        range: ByteRange::new(LARGE_START, 4096).unwrap(),
    };
    let work = WorkIdentity {
        operation_id: "query-fixture-range".into(),
        adapter_id: "query-fixture".into(),
        adapter_version: "1".into(),
        goal_id: "range-read".into(),
        input_capability_versions: BTreeSet::from([format!("{view}-capability@1")]),
        selector_sha256: canonical_identity_digest("target-selector-v1", &target).unwrap(),
        version_witness_sha256: canonical_identity_digest("query-fixture-version", &view).unwrap(),
        scope_witness_sha256: canonical_identity_digest("query-fixture-scope", &owner.key).unwrap(),
        ordering: OrderingRequirement::Unordered,
        policy_version: "query-fixture-policy".into(),
    };
    let definition = ActivityDefinition {
        work,
        stage: StructureStage::ReadVerification,
        subject: ActivitySubject::Target { selector: target },
        scope_id: "query-fixture-scope".into(),
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        requested_coverage: Some(coverage()),
        dependencies: dependencies.clone(),
        parameters: serde_json::json!({
            "locator": PRIVATE_LOCATOR,
            "password": PRIVATE_PASSWORD,
            "max": u64::MAX,
        }),
    };
    let record = persistence_sqlite::repositories::ActivityRecord {
        case_id: owner.key.case_id.clone(),
        run_id: owner.activity_run_id().unwrap(),
        work_key: definition.key().unwrap(),
        attempt_id: owner.attempt_id.clone(),
        owner_id: owner.owner_id.clone(),
        definition_sha256: definition.definition_digest().unwrap(),
        input_capability_ids: definition.work.input_capability_versions.clone(),
        target_id: definition.subject.identity().unwrap(),
        state: ActivityState::Pending,
        output_receipt: None,
        failure: None,
    };
    RunActivityRegistration {
        activity: record,
        definition: serde_json::to_value(definition).unwrap(),
        dependencies,
    }
}

pub fn total_changes(connection: &(impl CaseReadAccess + ?Sized)) -> u64 {
    connection.total_changes()
}
