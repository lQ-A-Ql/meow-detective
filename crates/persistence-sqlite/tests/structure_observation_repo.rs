use domain::structure::{
    AcquisitionId, NativeObservation, NativeVersion, ObservationDetail, ObservationIndex,
    ObservationLocation, SourceRevisionContent, SourceRevisionRef,
};
use persistence_sqlite::{
    repositories::{ObservationState, SourceRevisionRepo, StructureObservationRepo},
    test_fixtures::{self as activity, insert_case, insert_source},
    CaseWriteAccess, CaseWriteSession,
};

#[test]
fn observation_index_publication_is_immutable_and_revision_bound() {
    let conn = setup();
    let revision = bind_revision(&conn, "source-a", "case-a");
    let index = observation_index(&revision, "detail-a");
    let repo = StructureObservationRepo::new(&conn);
    repo.insert("case-a", &index, ObservationState::Pending)
        .unwrap();
    assert!(repo.list_published(&revision).unwrap().is_empty());
    repo.insert("case-a", &index, ObservationState::Published)
        .unwrap();
    assert_eq!(repo.list_published(&revision).unwrap(), vec![index.clone()]);
    repo.insert("case-a", &index, ObservationState::Published)
        .unwrap();
    assert_eq!(repo.count_published(&revision).unwrap(), 1);
    let mut next = index.clone();
    next.attempt_id = "attempt-2".into();
    next.generation = "generation-2".into();
    next.receipt = "b".repeat(64);
    repo.insert("case-a", &next, ObservationState::Pending)
        .unwrap();
    assert_eq!(repo.list_published(&revision).unwrap(), vec![index]);
    repo.insert("case-a", &next, ObservationState::Published)
        .unwrap();
    assert_eq!(repo.list_published(&revision).unwrap(), vec![next.clone()]);
    let mut conflict = next.clone();
    conflict.detail_blake3 = digest("different");
    assert!(repo
        .insert("case-a", &conflict, ObservationState::Published)
        .is_err());
    conflict = next.clone();
    conflict.receipt = "c".repeat(64);
    assert!(repo
        .insert("case-a", &conflict, ObservationState::Published)
        .is_err());
    activity::delete_source_record(&conn, "source-a").unwrap();
    assert_eq!(repo.list_published(&revision).unwrap(), vec![next]);
    activity::assert_observation_publication_is_immutable(&conn).unwrap();
}

#[test]
fn observation_index_rejects_cross_case_and_missing_revisions() {
    let conn = setup();
    let revision = bind_revision(&conn, "source-a", "case-a");
    let repo = StructureObservationRepo::new(&conn);
    let mut foreign = observation_index(&revision, "detail-b");
    foreign.source.case_id = "case-b".into();
    assert!(repo
        .insert("case-a", &foreign, ObservationState::Pending)
        .is_err());
    let mut missing = observation_index(&revision, "detail-c");
    missing.source.revision = 99;
    assert!(repo
        .insert("case-a", &missing, ObservationState::Pending)
        .is_err());
    let mut invalid = observation_index(&revision, "detail-d");
    invalid.detail_blake3 = "x".repeat(64);
    assert!(repo
        .insert("case-a", &invalid, ObservationState::Pending)
        .is_err());
}

#[test]
fn archive_checks_content_before_source_retirement_and_preserves_case_scope() {
    let conn = setup();
    let revision = bind_revision(&conn, "source-a", "case-a");
    let repo = StructureObservationRepo::new(&conn);
    let detail = ObservationDetail {
        details: serde_json::json!({"pvSize":4096}),
    };
    let mut index = observation_index(&revision, "detail");
    index.detail_blake3 = blake3::hash(&serde_json::to_vec(&detail).unwrap())
        .to_hex()
        .to_string();
    repo.insert("case-a", &index, ObservationState::Published)
        .unwrap();
    assert!(repo
        .archive_source("case-a", "source-a", |_| Ok(ObservationDetail {
            details: serde_json::json!({"pvSize":8192}),
        }))
        .is_err());
    assert!(repo.archived_detail("case-a", &index.id).unwrap().is_none());
    repo.archive_source("case-a", "source-a", |_| Ok(detail.clone()))
        .unwrap();
    activity::delete_source_record(&conn, "source-a").unwrap();
    assert_eq!(
        repo.archived_detail("case-a", &index.id).unwrap(),
        Some(detail)
    );
    assert!(repo.archived_detail("case-b", &index.id).unwrap().is_none());
}

fn setup() -> CaseWriteSession {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    insert_case(&conn, "case-a", "A").unwrap();
    insert_case(&conn, "case-b", "B").unwrap();
    insert_source(&conn, "case-a", "source-a", "A", "raw", "a.raw").unwrap();
    insert_source(&conn, "case-b", "source-b", "B", "raw", "b.raw").unwrap();
    conn
}

fn bind_revision(
    conn: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
    case_id: &str,
) -> SourceRevisionRef {
    SourceRevisionRepo::new(conn)
        .bind(
            case_id,
            source_id,
            &SourceRevisionContent::captured(
                AcquisitionId("acquisition-a".into()),
                4096,
                None,
                "a".repeat(64),
            ),
            true,
        )
        .unwrap()
}

fn observation_index(source: &SourceRevisionRef, digest_seed: &str) -> ObservationIndex {
    let observation = NativeObservation {
        native_identity: "lvm-pv:uuid".into(),
        version: NativeVersion::LvmLabel,
        location: ObservationLocation::SourceWindow {
            byte_offset: 0,
            byte_length: 2048,
        },
        parser_version: "fs-lvm/label-v1".into(),
        native_checksum_verified: true,
        details: serde_json::json!({"pvSize":4096}),
    };
    ObservationIndex::new(
        source.clone(),
        &observation,
        digest(digest_seed),
        "attempt-1".into(),
        "source.fjall".into(),
        "e".repeat(64),
    )
    .unwrap()
}

fn digest(seed: &str) -> String {
    blake3::hash(seed.as_bytes()).to_hex().to_string()
}
