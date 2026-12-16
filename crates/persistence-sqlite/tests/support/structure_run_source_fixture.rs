#[allow(dead_code)]
#[path = "structure_run_control_fixture.rs"]
mod registered;

use std::collections::BTreeSet;

use chrono::Utc;
use domain::{
    structure::{
        canonical_identity_digest, AcquisitionId, ActivityState, ActivitySubject,
        OrderingRequirement, RunOwner, RunRequestEnvelope, SourceCaptureRef, SourceRevisionContent,
        StructureInputRef, StructureSubmission, WorkIdentity,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_activity_repo::ActivityRecord,
    structure_run_repo::{RunActivityRegistration, RunRecord, StructureRunRepo},
};
use sha2::{Digest, Sha256};

pub use registered::Fixture;

pub fn capture(fixture: &Fixture) -> SourceCaptureRef {
    let submission: StructureSubmission =
        serde_json::from_value(fixture.run.registration.request.payload.clone()).unwrap();
    let StructureInputRef::Registered { capture } = &submission.inputs[0] else {
        panic!("registered source required")
    };
    capture.clone()
}

pub fn register(fixture: &Fixture, label: &str, captures: &[SourceCaptureRef]) -> RunRecord {
    let mut submission: StructureSubmission =
        serde_json::from_value(fixture.run.registration.request.payload.clone()).unwrap();
    submission.case_id = captures[0].source.case_id.clone();
    submission.inputs = captures
        .iter()
        .cloned()
        .map(|capture| StructureInputRef::Registered { capture })
        .collect();
    let mut registration = fixture.run.registration.clone();
    registration.owner.key.case_id = submission.case_id.clone();
    registration.owner.key.run_id = label.into();
    registration.owner.attempt_id = format!("{label}-attempt");
    registration.owner.owner_id = format!("{label}-owner");
    registration.client_request_key = label.into();
    registration.job_id = None;
    registration.request = RunRequestEnvelope::from_json(
        "structure-submission-v1",
        submission.fingerprint().unwrap(),
        &serde_json::to_string(&submission).unwrap(),
    )
    .unwrap();
    StructureRunRepo::new(&fixture.connection)
        .create(&registration)
        .unwrap()
        .run
}

pub fn raw_source(fixture: &Fixture, case_id: &str, source_id: &str) -> SourceCaptureRef {
    let path = fixture.directory.path().join(format!("{source_id}.raw"));
    std::fs::write(&path, source_id.as_bytes()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let source = DataSource {
        id: DataSourceId(source_id.into()),
        name: source_id.into(),
        kind: DataSourceKind::Raw,
        source_path: path,
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&fixture.connection)
        .insert_with_storage(
            &CaseId(case_id.into()),
            &source,
            &persistence_source::control::source_storage(&source.id.0, None, None),
        )
        .unwrap();
    let acquisition = AcquisitionId::new(format!("{source_id}-acquisition")).unwrap();
    let reference = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            case_id,
            source_id,
            &SourceRevisionContent::captured(
                acquisition.clone(),
                bytes.len() as u64,
                None,
                hex::encode(Sha256::digest(&bytes)),
            ),
            false,
        )
        .unwrap();
    SourceCaptureRef::new(reference, acquisition).unwrap()
}

pub fn derived_source(
    fixture: &Fixture,
    source_id: &str,
    kind: DataSourceKind,
    parents: &[SourceCaptureRef],
) -> SourceCaptureRef {
    let case_id = &parents[0].source.case_id;
    let parent_refs = parents
        .iter()
        .map(|capture| capture.source.clone())
        .collect::<Vec<_>>();
    let acquisition = AcquisitionId::new(format!("{source_id}-acquisition")).unwrap();
    let source = DataSource {
        id: DataSourceId(source_id.into()),
        name: source_id.into(),
        kind,
        source_path: fixture.directory.path().join(source_id),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&fixture.connection)
        .insert_with_storage(
            &CaseId(case_id.clone()),
            &source,
            &persistence_source::control::source_storage(&source.id.0, None, None),
        )
        .unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    revisions
        .bind_inputs(case_id, source_id, &parent_refs)
        .unwrap();
    let reference = revisions
        .bind(
            case_id,
            source_id,
            &SourceRevisionContent::derived(
                acquisition.clone(),
                4,
                canonical_identity_digest("structure-source-inputs-v1", &parent_refs).unwrap(),
            ),
            false,
        )
        .unwrap();
    SourceCaptureRef::new(reference, acquisition).unwrap()
}

pub fn source_activity(fixture: &Fixture, owner: &RunOwner, capture: &SourceCaptureRef) {
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    revisions.require_current(&capture.source).unwrap();
    let dependencies = revisions.dependency_revisions(&capture.source).unwrap();
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    let work = WorkIdentity {
        operation_id: "inspect-source".into(),
        adapter_id: "registered-source-metadata".into(),
        adapter_version: "1".into(),
        goal_id: "inventory".into(),
        input_capability_versions: BTreeSet::from([canonical_identity_digest(
            "source-capture-v1",
            capture,
        )
        .unwrap()]),
        selector_sha256: subject.selector_digest().unwrap(),
        version_witness_sha256: canonical_identity_digest("source-capture-v1", capture).unwrap(),
        scope_witness_sha256: canonical_identity_digest("source-read-scope-v1", &dependencies)
            .unwrap(),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    };
    let definition = serde_json::json!({
        "work": work,
        "subject": subject,
        "requestedCoverage": null,
        "dependencies": [],
    });
    let activity = ActivityRecord {
        case_id: owner.key.case_id.clone(),
        run_id: owner.activity_run_id().unwrap(),
        work_key: work.key().unwrap(),
        attempt_id: owner.attempt_id.clone(),
        owner_id: owner.owner_id.clone(),
        definition_sha256: canonical_identity_digest(
            "structure-activity-definition-v1",
            &definition,
        )
        .unwrap(),
        input_capability_ids: work.input_capability_versions,
        target_id: subject.identity().unwrap(),
        state: ActivityState::Pending,
        output_receipt: None,
        failure: None,
    };
    StructureRunRepo::new(&fixture.connection)
        .register_activities(
            owner,
            &[RunActivityRegistration {
                activity,
                definition,
                dependencies: BTreeSet::new(),
            }],
        )
        .unwrap();
}
