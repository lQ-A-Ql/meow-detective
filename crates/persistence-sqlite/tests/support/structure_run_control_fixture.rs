use std::{collections::BTreeSet, path::PathBuf};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, ByteRange, ReadPriority, RunKey, RunOwner, RunRequestEnvelope, RunState,
        SourceCaptureRef, SourceRevisionContent, StructureGoal, StructureRequest,
        StructureResourcePolicy, StructureSubmission, TargetSelector, VersionSelection,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, JobId,
};
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    job_repo::JobRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_run_control_repo::RunControlScope,
    structure_run_repo::{RunRecord, RunRegistration, StructureRunRepo},
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

pub struct Fixture {
    pub directory: tempfile::TempDir,
    pub connection: Connection,
    pub run: RunRecord,
    pub job: JobId,
    pub targets: Vec<TargetSelector>,
}

impl Fixture {
    pub fn new() -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/structure-run-control");
        std::fs::create_dir_all(&parent).unwrap();
        let directory = tempfile::tempdir_in(parent).unwrap();
        let connection =
            persistence_sqlite::open_or_create(&directory.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        connection
            .execute(
                "INSERT INTO cases(id,name) VALUES('control-case','Control')",
                [],
            )
            .unwrap();
        let case = CaseId("control-case".into());
        let path = directory.path().join("source.raw");
        std::fs::write(&path, b"actual control repository evidence").unwrap();
        let source = DataSource {
            id: DataSourceId("control-source".into()),
            name: "Control evidence".into(),
            kind: DataSourceKind::Raw,
            source_path: path.clone(),
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&connection)
            .insert_with_storage(
                &case,
                &source,
                &DataSourceStorage::source_db(&source.id.0, None, None),
            )
            .unwrap();
        let bytes = std::fs::read(path).unwrap();
        let acquisition = AcquisitionId::new("control-acquisition").unwrap();
        let revision = SourceRevisionRepo::new(&connection)
            .bind(
                &case.0,
                &source.id.0,
                &SourceRevisionContent::captured(
                    acquisition.clone(),
                    bytes.len() as u64,
                    None,
                    hex::encode(Sha256::digest(&bytes)),
                ),
                true,
            )
            .unwrap();
        let capture = SourceCaptureRef::new(revision, acquisition).unwrap();
        let targets = vec![
            TargetSelector::Block {
                view_id: "requested-control-view".into(),
                range: ByteRange::new(0, 4).unwrap(),
            },
            TargetSelector::Block {
                view_id: "requested-control-view".into(),
                range: ByteRange::new(4, 4).unwrap(),
            },
        ];
        let submission = StructureSubmission::from_registered(&StructureRequest {
            case_id: case.0.clone(),
            source_scope: vec![capture],
            targets: targets.clone(),
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::RangeRead]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: StructureResourcePolicy {
                bytes: 32 * 1024 * 1024,
                readers: 2,
                handles: 4,
                cpu: 2,
                io_domains: 2,
                priority: ReadPriority::Normal,
                deadline_unix_ms: None,
                active_work_items: 64,
                page_rows: 128,
                page_bytes: 1024 * 1024,
            },
            adapter_hints: BTreeSet::new(),
        })
        .unwrap();
        let job = JobRepo::new(&connection)
            .create(&case.0, "Control evidence request")
            .unwrap();
        let run = StructureRunRepo::new(&connection)
            .create(&RunRegistration {
                owner: RunOwner {
                    key: RunKey {
                        case_id: case.0,
                        run_id: "control-run".into(),
                    },
                    attempt_id: "initial-attempt".into(),
                    owner_id: "initial-owner".into(),
                },
                client_request_key: "control-request".into(),
                request: RunRequestEnvelope::from_json(
                    "structure-submission-v1",
                    submission.fingerprint().unwrap(),
                    &serde_json::to_string(&submission).unwrap(),
                )
                .unwrap(),
                engine_version: "structure-runtime/3".into(),
                policy_version: "structure-production/1".into(),
                job_id: Some(job.0.clone()),
            })
            .unwrap()
            .run;
        Self {
            directory,
            connection,
            run,
            job,
            targets,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.directory.path().join("app.db")
    }

    pub fn target(&self, index: usize) -> RunControlScope {
        RunControlScope::Targets {
            target_ids: BTreeSet::from([self.targets[index].identity().unwrap()]),
        }
    }

    pub fn next(&self, label: &str) -> RunOwner {
        RunOwner {
            key: self.run.key().clone(),
            attempt_id: format!("attempt-{label}"),
            owner_id: format!("owner-{label}"),
        }
    }

    pub fn cancel_attempt(&self) {
        let owner = &self.run.registration.owner;
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            &self.connection,
        )
        .cancel(owner, &RunControlScope::Run)
        .unwrap();
        StructureRunRepo::new(&self.connection)
            .transition(owner, RunState::Queued, RunState::Cancelled)
            .unwrap();
        JobRepo::new(&self.connection)
            .cancel(&self.job, "Control request cancelled")
            .unwrap();
    }
}
