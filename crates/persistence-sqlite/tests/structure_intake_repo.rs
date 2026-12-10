use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, SourceCaptureRef, SourceRevisionContent, StructureIntakeRef, TargetFailure,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    datasource_repo::{DataSourceRepo, DataSourceStorage},
    source_revision_repo::SourceRevisionRepo,
    structure_intake_repo::{
        StructureIntakeError, StructureIntakeRecord, StructureIntakeRepo, StructureIntakeState,
    },
};

struct Fixture {
    directory: tempfile::TempDir,
    connection: rusqlite::Connection,
    input: StructureIntakeRef,
}

impl Fixture {
    fn new() -> Self {
        let parent =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-structure-intakes");
        std::fs::create_dir_all(&parent).unwrap();
        let directory = tempfile::tempdir_in(parent).unwrap();
        let connection =
            persistence_sqlite::open_or_create(&directory.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case_id = uuid::Uuid::new_v4().to_string();
        connection
            .execute(
                "INSERT INTO cases(id,name) VALUES(?1,'Intake authorization')",
                [&case_id],
            )
            .unwrap();
        Self {
            directory,
            connection,
            input: StructureIntakeRef {
                case_id,
                ticket_id: uuid::Uuid::new_v4().to_string(),
                source_id: uuid::Uuid::new_v4().to_string(),
                acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
            },
        }
    }

    fn ticket(&self) -> StructureIntakeRecord {
        StructureIntakeRecord::pending(
            self.input.clone(),
            "a".repeat(64),
            serde_json::json!({
                "path": self.directory.path().join("input.raw"),
                "sourceKind": "Raw"
            })
            .to_string(),
        )
        .unwrap()
    }

    fn register_source(&self) -> SourceCaptureRef {
        let path = self.directory.path().join("input.raw");
        let bytes = b"authorized source input";
        std::fs::write(&path, bytes).unwrap();
        let source = DataSource {
            id: DataSourceId(self.input.source_id.clone()),
            name: "Input source".into(),
            kind: DataSourceKind::Raw,
            source_path: path,
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&self.connection)
            .insert_with_storage(
                &CaseId(self.input.case_id.clone()),
                &source,
                &DataSourceStorage::source_db(&source.id.0, None, None),
            )
            .unwrap();
        let reference = SourceRevisionRepo::new(&self.connection)
            .bind(
                &self.input.case_id,
                &self.input.source_id,
                &SourceRevisionContent::observed(
                    self.input.acquisition_id.clone(),
                    bytes.len() as u64,
                    None,
                ),
                true,
            )
            .unwrap();
        SourceCaptureRef::new(reference, self.input.acquisition_id.clone()).unwrap()
    }
}

#[test]
fn authorization_is_persisted_before_a_source_revision_exists() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    let ticket = fixture.ticket();
    assert!(repo.insert_pending(&ticket).unwrap());
    assert_eq!(
        repo.find(&fixture.input.case_id, &fixture.input.ticket_id)
            .unwrap(),
        Some(ticket.clone())
    );
    assert!(ticket.capture.is_none());
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.input.case_id, &fixture.input.source_id)
        .is_err());
}

#[test]
fn replay_is_idempotent_and_different_authorization_cannot_replace_a_ticket() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    let ticket = fixture.ticket();
    repo.insert_pending(&ticket).unwrap();
    assert!(!repo.insert_pending(&ticket).unwrap());
    let mut changed = ticket.clone();
    changed.request_sha256 = "b".repeat(64);
    assert!(matches!(
        repo.insert_pending(&changed),
        Err(StructureIntakeError::ConflictingAuthorization)
    ));
    let stored = repo
        .find(&fixture.input.case_id, &fixture.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored, ticket);
}

#[test]
fn only_the_claimed_owner_can_freeze_the_authorized_actual_revision() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    repo.insert_pending(&fixture.ticket()).unwrap();
    assert!(repo
        .claim(&fixture.input.case_id, &fixture.input.ticket_id, "owner-a")
        .unwrap());
    assert!(!repo
        .claim(&fixture.input.case_id, &fixture.input.ticket_id, "owner-b")
        .unwrap());
    let capture = fixture.register_source();
    assert!(matches!(
        repo.freeze(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner-b",
            &capture
        ),
        Err(StructureIntakeError::LostOwner)
    ));
    repo.freeze(
        &fixture.input.case_id,
        &fixture.input.ticket_id,
        "owner-a",
        &capture,
    )
    .unwrap();
    repo.freeze(
        &fixture.input.case_id,
        &fixture.input.ticket_id,
        "owner-a",
        &capture,
    )
    .unwrap();
    let stored = repo
        .find(&fixture.input.case_id, &fixture.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, StructureIntakeState::Frozen);
    assert_eq!(stored.capture, Some(capture));
}

#[test]
fn foreign_source_and_changed_revision_are_rejected_before_freezing() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    repo.insert_pending(&fixture.ticket()).unwrap();
    repo.claim(&fixture.input.case_id, &fixture.input.ticket_id, "owner")
        .unwrap();
    let capture = fixture.register_source();
    let mut foreign = capture.clone();
    foreign.source.source_id = uuid::Uuid::new_v4().to_string();
    assert!(matches!(
        repo.freeze(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner",
            &foreign
        ),
        Err(StructureIntakeError::SourceMismatch)
    ));
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &fixture.input.case_id,
            &fixture.input.source_id,
            &SourceRevisionContent::observed(fixture.input.acquisition_id.clone(), 999, None),
            true,
        )
        .unwrap();
    assert!(repo
        .freeze(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner",
            &capture
        )
        .is_err());
    assert_eq!(
        repo.find(&fixture.input.case_id, &fixture.input.ticket_id)
            .unwrap()
            .unwrap()
            .state,
        StructureIntakeState::Pending
    );
}

#[test]
fn failed_input_keeps_its_typed_reason_and_cannot_be_refrozen() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    repo.insert_pending(&fixture.ticket()).unwrap();
    repo.claim(&fixture.input.case_id, &fixture.input.ticket_id, "owner")
        .unwrap();
    let failure = TargetFailure::IoUnavailable;
    for _ in 0..2 {
        repo.fail(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner",
            &failure,
        )
        .unwrap();
    }
    let stored = repo
        .find(&fixture.input.case_id, &fixture.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, StructureIntakeState::Failed);
    assert_eq!(stored.failure, Some(failure));
    let capture = fixture.register_source();
    assert!(repo
        .freeze(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner",
            &capture
        )
        .is_err());
}

#[test]
fn database_rejects_authorization_changes_and_cross_case_lookups_are_empty() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    repo.insert_pending(&fixture.ticket()).unwrap();
    assert!(fixture
        .connection
        .execute(
            "UPDATE structure_intakes SET request_sha256=?1 WHERE case_id=?2 AND ticket_id=?3",
            rusqlite::params![
                "b".repeat(64),
                fixture.input.case_id,
                fixture.input.ticket_id
            ]
        )
        .is_err());
    assert!(repo
        .find("another-case", &fixture.input.ticket_id)
        .unwrap()
        .is_none());
}

#[test]
fn concurrent_connections_cannot_both_claim_a_ticket() {
    let fixture = Fixture::new();
    let repo = StructureIntakeRepo::new(&fixture.connection);
    repo.insert_pending(&fixture.ticket()).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let outcomes = std::thread::scope(|workers| {
        let handles = ["owner-a", "owner-b"].map(|owner| {
            let barrier = &barrier;
            let case_id = &fixture.input.case_id;
            let ticket_id = &fixture.input.ticket_id;
            let path = fixture.directory.path().join("app.db");
            workers.spawn(move || {
                let connection = rusqlite::Connection::open(path).unwrap();
                connection.busy_timeout(Duration::from_secs(2)).unwrap();
                barrier.wait();
                StructureIntakeRepo::new(&connection)
                    .claim(case_id, ticket_id, owner)
                    .unwrap()
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(outcomes.into_iter().filter(|claimed| *claimed).count(), 1);
}

#[test]
fn raw_source_observation_requires_a_metadata_only_revision() {
    use sha2::{Digest, Sha256};

    for content_verified in [false, true] {
        let fixture = Fixture::new();
        let repository = StructureIntakeRepo::new(&fixture.connection);
        repository.insert_pending(&fixture.ticket()).unwrap();
        repository
            .claim(&fixture.input.case_id, &fixture.input.ticket_id, "owner")
            .unwrap();
        let mut capture = fixture.register_source();
        if content_verified {
            let bytes = std::fs::read(fixture.directory.path().join("input.raw")).unwrap();
            let revision = SourceRevisionRepo::new(&fixture.connection)
                .bind(
                    &fixture.input.case_id,
                    &fixture.input.source_id,
                    &SourceRevisionContent::captured(
                        fixture.input.acquisition_id.clone(),
                        bytes.len() as u64,
                        None,
                        hex::encode(Sha256::digest(&bytes)),
                    ),
                    true,
                )
                .unwrap();
            capture =
                SourceCaptureRef::new(revision, fixture.input.acquisition_id.clone()).unwrap();
        }
        let result = repository.observe(
            &fixture.input.case_id,
            &fixture.input.ticket_id,
            "owner",
            &capture,
        );
        let stored = repository
            .find(&fixture.input.case_id, &fixture.input.ticket_id)
            .unwrap()
            .unwrap();
        if content_verified {
            assert!(matches!(result, Err(StructureIntakeError::SourceMismatch)));
            assert_eq!(stored.state, StructureIntakeState::Pending);
            assert!(stored.capture.is_none());
        } else {
            result.unwrap();
            assert_eq!(stored.state, StructureIntakeState::Observed);
            assert_eq!(stored.capture, Some(capture));
        }
    }
}
