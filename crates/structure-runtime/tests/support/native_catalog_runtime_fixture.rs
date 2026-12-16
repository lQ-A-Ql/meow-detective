use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{
        ReadPriority, RunKey, RunOwner, RunRequestEnvelope, RunState, SourceCaptureRef,
        StructureGoal, StructureResourcePolicy, StructureSubmission, VersionSelection,
    },
    CaseId, JobId,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::StructureRunRepo;

pub struct Fixture {
    pub connection: persistence_sqlite::CaseWriteSession,
    pub root: tempfile::TempDir,
    pub case_id: CaseId,
    pub job_id: JobId,
    pub cancel: Arc<AtomicBool>,
}

impl Fixture {
    pub fn new() -> Self {
        let workspace = repository().join("target/test-workspaces/native-catalog-runtime");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::tempdir_in(workspace).unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db"))
                .unwrap();
        connection.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        persistence_sqlite::test_fixtures::insert_case(
            &connection,
            &case_id.0,
            "Native catalog runtime",
        )
        .unwrap();
        let job_id = JobRepo::new(&connection)
            .create(&case_id.0, "structure_run")
            .unwrap();
        Self {
            root,
            connection,
            case_id,
            job_id,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn request(&self, captures: Vec<SourceCaptureRef>) -> domain::structure::StructureRequest {
        domain::structure::StructureRequest {
            case_id: self.case_id.0.clone(),
            source_scope: captures,
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: policy(),
            adapter_hints: BTreeSet::new(),
        }
    }

    pub fn running(&self, request: &domain::structure::StructureRequest, name: &str) -> RunOwner {
        self.create_running(request, name, Some(self.job_id.0.clone()))
    }

    pub(super) fn create_running(
        &self,
        request: &domain::structure::StructureRequest,
        name: &str,
        job_id: Option<String>,
    ) -> RunOwner {
        let submission = StructureSubmission::from_registered(request).unwrap();
        let registration = RunRegistration {
            owner: RunOwner {
                key: RunKey {
                    case_id: self.case_id.0.clone(),
                    run_id: name.into(),
                },
                attempt_id: format!("{name}-attempt"),
                owner_id: "catalog-owner".into(),
            },
            client_request_key: format!("native-catalog:{name}"),
            request: RunRequestEnvelope::from_json(
                "structure-submission-v1",
                submission.fingerprint().unwrap(),
                &serde_json::to_string(&submission).unwrap(),
            )
            .unwrap(),
            engine_version: "structure-runtime/3".into(),
            policy_version: "structure-production/1".into(),
            job_id,
        };
        let repository = StructureRunRepo::new(&self.connection);
        let owner = repository
            .create(&registration)
            .unwrap()
            .run
            .registration
            .owner;
        repository
            .transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        owner
    }
}

pub fn policy() -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: source_kernel::resources::GLOBAL_BYTES,
        readers: 2,
        handles: 64,
        cpu: 1,
        io_domains: 1,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 32,
        page_rows: 512,
        page_bytes: 1024 * 1024,
    }
}

pub(super) fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
