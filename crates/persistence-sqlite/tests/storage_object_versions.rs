use domain::evidence_lineage::{EvidenceRef, UnavailableReason};
use domain::structure::{
    AcquisitionId, MdMetadataVersion, NativeObjectId, NativeVersion, RevisionConsistency,
    SourceRevisionContent, SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind,
};
use persistence_sqlite::{
    repositories::{
        EvidenceLineageRepo, SourceRevisionRepo, StorageObjectRecord, StorageObjectRepo,
    },
    test_fixtures::{self as metadata, insert_case, insert_source},
    CaseWriteAccess, CaseWriteSession,
};

#[test]
fn object_identity_stays_stable_while_versions_accumulate() {
    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let first_parent = revisions
        .bind(
            "case-a",
            "physical",
            &SourceRevisionContent::captured(
                AcquisitionId("physical".into()),
                4096,
                None,
                "a".repeat(64),
            ),
            true,
        )
        .unwrap();
    let derived_one = bind_derived(&conn, "md-one");
    revisions
        .bind_inputs("case-a", "md-one", std::slice::from_ref(&first_parent))
        .unwrap();
    let version_one = version(first_parent.clone(), 4, "b".repeat(64));
    let repo = StorageObjectRepo::new(&conn);
    repo.insert_if_absent(&object_record(&version_one, "case-a"))
        .unwrap();
    repo.bind_version("case-a", &derived_one.source_id, &version_one)
        .unwrap();
    repo.bind_version("case-a", &derived_one.source_id, &version_one)
        .unwrap();

    let second_parent = revisions
        .bind(
            "case-a",
            "physical",
            &SourceRevisionContent::captured(
                AcquisitionId("physical".into()),
                4096,
                None,
                "c".repeat(64),
            ),
            true,
        )
        .unwrap();
    let derived_two = bind_derived(&conn, "md-two");
    revisions
        .bind_inputs("case-a", "md-two", std::slice::from_ref(&second_parent))
        .unwrap();
    let version_two = version(second_parent, 5, "d".repeat(64));
    assert_eq!(version_one.storage_object_id, version_two.storage_object_id);
    assert_ne!(version_one.id, version_two.id);
    repo.bind_version("case-a", &derived_two.source_id, &version_two)
        .unwrap();

    let versions = repo
        .versions_for_object("case-a", &version_one.storage_object_id)
        .unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions.contains(&version_one));
    assert!(versions.contains(&version_two));
    assert_eq!(
        repo.find(&version_one.storage_object_id)
            .unwrap()
            .unwrap()
            .identity_state,
        "proven"
    );
    assert_eq!(
        repo.version_for_source("case-a", "md-one").unwrap(),
        Some(version_one)
    );
    assert!(repo.version_for_source("case-b", "md-one").is_err());
}

#[test]
fn same_native_version_with_different_mapping_marks_identity_conflicted() {
    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let parent = revisions
        .bind(
            "case-a",
            "physical",
            &SourceRevisionContent::captured(
                AcquisitionId("physical".into()),
                4096,
                None,
                "a".repeat(64),
            ),
            true,
        )
        .unwrap();
    let first = bind_derived(&conn, "md-one");
    revisions
        .bind_inputs("case-a", "md-one", std::slice::from_ref(&parent))
        .unwrap();
    let version_one = version(parent.clone(), 7, "b".repeat(64));
    let repo = StorageObjectRepo::new(&conn);
    repo.insert_if_absent(&object_record(&version_one, "case-a"))
        .unwrap();
    repo.bind_version("case-a", &first.source_id, &version_one)
        .unwrap();

    let second = bind_derived(&conn, "md-two");
    revisions
        .bind_inputs("case-a", "md-two", std::slice::from_ref(&parent))
        .unwrap();
    let version_two = version(parent, 7, "c".repeat(64));
    repo.bind_version("case-a", &second.source_id, &version_two)
        .unwrap();

    assert_eq!(
        repo.find(&version_one.storage_object_id)
            .unwrap()
            .unwrap()
            .identity_state,
        "conflicted"
    );
    assert!(repo
        .bind_version("case-a", &second.source_id, &version_two)
        .is_ok());
    let lineage = EvidenceLineageRepo::new(&conn);
    for conflicted in [version_one, version_two] {
        let reference = EvidenceRef::object_version("case-a", conflicted.id).unwrap();
        let availability = lineage.availability(&reference).unwrap();
        assert_eq!(
            availability.gaps()[0].reason(),
            UnavailableReason::VersionConflict
        );
    }
}

#[test]
fn duplicate_native_ids_preserve_each_version_bound_to_its_own_parent() {
    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let objects = StorageObjectRepo::new(&conn);
    let lineage = EvidenceLineageRepo::new(&conn);
    let mut references = Vec::new();
    for (id, mapping) in [("disk-one", 'a'), ("disk-two", 'b'), ("disk-three", 'c')] {
        insert_source(&conn, "case-a", id, id, "raw", id).unwrap();
        let parent = revisions
            .bind(
                "case-a",
                id,
                &SourceRevisionContent::observed(AcquisitionId("physical".into()), 4096, None),
                true,
            )
            .unwrap();
        let derived = bind_derived(&conn, &format!("md-{id}"));
        revisions
            .bind_inputs("case-a", &derived.source_id, std::slice::from_ref(&parent))
            .unwrap();
        let item = version(parent, 7, mapping.to_string().repeat(64));
        objects
            .insert_if_absent(&object_record(&item, "case-a"))
            .unwrap();
        objects
            .bind_version("case-a", &derived.source_id, &item)
            .unwrap();
        references.push(EvidenceRef::object_version("case-a", item.id).unwrap());
    }
    for reference in &references {
        assert!(lineage.availability(reference).unwrap().is_available());
    }
    metadata::delete_source_record(&conn, "md-disk-two").unwrap();
    assert!(lineage.availability(&references[0]).unwrap().is_available());
    assert!(!lineage.availability(&references[1]).unwrap().is_available());
    assert!(lineage.availability(&references[2]).unwrap().is_available());
}

#[test]
fn removing_publications_preserves_one_case_owned_version_and_its_inputs() {
    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let parent = revisions
        .bind(
            "case-b",
            "source-b",
            &SourceRevisionContent::captured(
                AcquisitionId("source-b".into()),
                4096,
                None,
                "a".repeat(64),
            ),
            true,
        )
        .unwrap();
    let derived = bind_derived(&conn, "md-one");
    revisions
        .bind_inputs("case-a", "md-one", std::slice::from_ref(&parent))
        .unwrap_err();
    let parent = revisions
        .bind(
            "case-a",
            "physical",
            &SourceRevisionContent::captured(
                AcquisitionId("physical".into()),
                4096,
                None,
                "b".repeat(64),
            ),
            true,
        )
        .unwrap();
    revisions
        .bind_inputs("case-a", "md-one", std::slice::from_ref(&parent))
        .unwrap();
    let version = version(parent.clone(), 8, "c".repeat(64));
    let repo = StorageObjectRepo::new(&conn);
    repo.insert_if_absent(&object_record(&version, "case-a"))
        .unwrap();
    repo.bind_version("case-a", &derived.source_id, &version)
        .unwrap();
    bind_derived(&conn, "md-two");
    revisions
        .bind_inputs("case-a", "md-two", std::slice::from_ref(&parent))
        .unwrap();
    repo.bind_version("case-a", "md-two", &version).unwrap();
    assert!(repo.bind_version("case-a", "source-b", &version).is_err());
    assert!(metadata::attempt_storage_object_adapter_update(&conn).is_err());
    assert!(metadata::foreign_keys_enabled(&conn).unwrap());
    metadata::delete_source_record(&conn, "md-one").unwrap();
    assert_eq!(
        repo.version_for_source("case-a", "md-two").unwrap(),
        Some(version.clone())
    );
    metadata::delete_source_record(&conn, "md-two").unwrap();
    assert!(repo.find(&version.storage_object_id).unwrap().is_some());
    assert_eq!(
        repo.versions_for_object("case-a", &version.storage_object_id)
            .unwrap(),
        vec![version]
    );
}

fn setup() -> CaseWriteSession {
    let session = CaseWriteSession::open_in_memory().unwrap();
    session.run_migrations().unwrap();
    insert_case(&session, "case-a", "A").unwrap();
    insert_case(&session, "case-b", "B").unwrap();
    insert_source(&session, "case-a", "physical", "P", "raw", "p.raw").unwrap();
    insert_source(&session, "case-b", "source-b", "B", "raw", "b.raw").unwrap();
    session
}

fn bind_derived(conn: &(impl CaseWriteAccess + ?Sized), source_id: &str) -> SourceRevisionRef {
    insert_source(conn, "case-a", source_id, source_id, "md_raid", source_id).unwrap();
    SourceRevisionRepo::new(conn)
        .bind(
            "case-a",
            source_id,
            &SourceRevisionContent::derived(
                AcquisitionId(format!("acquisition:{source_id}")),
                4096,
                format!("version:{source_id}"),
            ),
            true,
        )
        .unwrap()
}

fn version(parent: SourceRevisionRef, events: u64, mapping: String) -> StorageObjectVersion {
    StorageObjectVersion::new(
        NativeObjectId::new(
            "fs-lvm",
            "mdraid.array_uuid",
            "00112233445566778899aabbccddeeff",
            "case-a:physical",
        )
        .unwrap(),
        vec![AcquisitionId("physical".into())],
        "fs-lvm/mdraid-v3".into(),
        "mdraid-policy-v1".into(),
        mapping,
        vec![parent],
        vec![NativeVersion::Md {
            metadata_version: MdMetadataVersion::V1_2,
            events,
        }],
        RevisionConsistency::Coherent,
        StorageObjectVersionKind::DerivedOutput,
    )
    .unwrap()
}

fn object_record(version: &StorageObjectVersion, case_id: &str) -> StorageObjectRecord {
    StorageObjectRecord {
        id: version.storage_object_id.clone(),
        case_id: case_id.into(),
        object_kind: domain::StorageObjectKind::MdRaid.as_str().into(),
        name: "Native MD".into(),
        identity_state: "proven".into(),
        status: "discovered".into(),
        provenance_json: "{}".into(),
    }
}
