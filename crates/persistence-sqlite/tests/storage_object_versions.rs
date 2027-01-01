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
fn md_lineage_resolves_direct_and_logical_members_from_the_bound_plan() {
    use domain::structure::{SnapshotAnalysisReceipt, SourceCaptureRef, StructureAttemptRef};
    use persistence_sqlite::repositories::SnapshotExecutionEvidence;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};

    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let acquisition = AcquisitionId("physical".into());
    let disk = revisions
        .bind(
            "case-a",
            "physical",
            &SourceRevisionContent::observed(acquisition.clone(), 4096, None),
            true,
        )
        .unwrap();
    let parent = SourceCaptureRef::new(disk.clone(), acquisition).unwrap();
    let source = bind_derived(&conn, "md-one");
    revisions
        .bind_inputs("case-a", &source.source_id, std::slice::from_ref(&disk))
        .unwrap();
    let version = version(disk.clone(), 4, "b".repeat(64));
    let capture =
        SourceCaptureRef::new(source.clone(), AcquisitionId("acquisition:md-one".into())).unwrap();
    let snapshot = |payload: &Value| {
        let receipt = SnapshotAnalysisReceipt::new(
            source.clone(),
            vec![source.clone(), disk.clone()],
            "md-one".into(),
            ["member".into()].into(),
            "generation".into(),
            version.mapping_digest.clone(),
            hex::encode(Sha256::digest(serde_json::to_vec(payload).unwrap())),
            StructureAttemptRef {
                attempt_id: "attempt".into(),
                owner: "owner".into(),
            },
            "native".into(),
            version.policy_version.clone(),
        )
        .unwrap();
        SnapshotExecutionEvidence::native(&receipt, "derived", payload)
    };
    let mut payload = json!({
        "capture": capture,
        "version": version,
        "plan": {
            "parents": [{"capture": parent}],
            "plan": {"kind":"md", "plan":{
                "sourceContent":[{"input":{"sourcePath":"p.raw"},"windows":[{"start":0,"length":4096}]}],
                "members":[
                    {"origin":{"kind":"direct","source_path":"p.raw"}},
                    {"origin":{"kind":"lvm","identity":{"pvSources":[
                        {"sourcePath":"p.raw","offset":0},{"sourcePath":"p.raw","offset":2048}
                    ]}}}
                ]
            }}
        }
    });
    let evidence = snapshot(&payload).unwrap();
    let expected = EvidenceRef::source_revision(disk.clone()).unwrap();
    for index in 0..2 {
        let (member, inputs) = evidence.native_member(index).unwrap();
        assert_eq!(member, &payload["plan"]["plan"]["plan"]["members"][index]);
        assert_eq!(inputs, std::slice::from_ref(&expected));
    }
    assert!(evidence.native_member(2).is_err());
    payload["plan"]["plan"]["plan"]["sourceContent"][0] = json!({"sourcePath":"unbound.raw"});
    assert!(snapshot(&payload).is_err());
    payload["plan"]["plan"]["plan"]["sourceContent"][0] = json!({"sourcePath":"p.raw"});
    assert!(snapshot(&payload).is_ok());
    payload["plan"]["parents"][0]["capture"]["source"]["revision"] = (disk.revision + 1).into();
    assert!(snapshot(&payload).is_err());
    payload["plan"]["parents"] = json!([]);
    assert!(snapshot(&payload).is_err());
}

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
fn reordered_parent_sets_reuse_a_version_and_conflict_only_on_different_mappings() {
    let conn = setup();
    let revisions = SourceRevisionRepo::new(&conn);
    let objects = StorageObjectRepo::new(&conn);
    let mut parents = Vec::new();
    for id in ["disk-b", "disk-a", "disk-c"] {
        insert_source(&conn, "case-a", id, id, "raw", id).unwrap();
        parents.push(
            revisions
                .bind(
                    "case-a",
                    id,
                    &SourceRevisionContent::observed(AcquisitionId("physical".into()), 4096, None),
                    true,
                )
                .unwrap(),
        );
    }

    let publish = |id: &str, inputs: &[SourceRevisionRef], mapping: char| {
        bind_derived(&conn, id);
        revisions.bind_inputs("case-a", id, inputs).unwrap();
        let item = version_with_parents(inputs.to_vec(), 7, mapping.to_string().repeat(64));
        objects
            .insert_if_absent(&object_record(&item, "case-a"))
            .unwrap();
        objects.bind_version("case-a", id, &item).unwrap();
        item
    };
    let first = publish("array-one", &parents[..2], 'a');
    parents.swap(0, 1);
    assert_eq!(publish("array-two", &parents[..2], 'a'), first);
    let mut reordered = first.clone();
    reordered.parent_source_revisions.reverse();
    assert!(reordered.validate().is_err());

    publish("array-three", &parents[1..], 'b');
    let state = || {
        objects
            .find(&first.storage_object_id)
            .unwrap()
            .unwrap()
            .identity_state
    };
    assert_eq!(state(), "proven");
    publish("array-four", &parents[..2], 'c');
    assert_eq!(state(), "conflicted");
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
        assert_eq!(
            objects
                .find(&item.storage_object_id)
                .unwrap()
                .unwrap()
                .identity_state,
            "proven"
        );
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

#[test]
fn concurrent_version_binding_waits_for_an_existing_publication() {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut writer = CaseWriteSession::open_or_create(&path).unwrap();
    populate(&writer);
    let contender = CaseWriteSession::open_existing(&path).unwrap();
    let revisions = SourceRevisionRepo::new(&writer);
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
    bind_derived(&writer, "md-one");
    revisions
        .bind_inputs("case-a", "md-one", std::slice::from_ref(&parent))
        .unwrap();
    let version = version(parent, 4, "b".repeat(64));
    StorageObjectRepo::new(&writer)
        .insert_if_absent(&object_record(&version, "case-a"))
        .unwrap();

    let (started, ready) = channel();
    let (finished, result) = channel();
    std::thread::scope(|scope| {
        writer
            .with_immediate_tx::<_, persistence_sqlite::DbError>(|tx| {
                StorageObjectRepo::new(tx).bind_version("case-a", "md-one", &version)?;
                let pending = &version;
                scope.spawn(move || {
                    let repo = StorageObjectRepo::new(&contender);
                    started.send(()).unwrap();
                    finished
                        .send(repo.bind_version("case-a", "md-one", pending))
                        .unwrap();
                });
                ready.recv().unwrap();
                let early = result.recv_timeout(Duration::from_millis(200));
                assert!(matches!(early, Err(RecvTimeoutError::Timeout)), "{early:?}");
                Ok(())
            })
            .unwrap();
        result.recv().unwrap().unwrap();
    });
    assert_eq!(
        StorageObjectRepo::new(&writer)
            .version_for_source("case-a", "md-one")
            .unwrap(),
        Some(version)
    );
}

fn setup() -> CaseWriteSession {
    let session = CaseWriteSession::open_in_memory().unwrap();
    populate(&session);
    session
}

fn populate(session: &CaseWriteSession) {
    session.run_migrations().unwrap();
    insert_case(session, "case-a", "A").unwrap();
    insert_case(session, "case-b", "B").unwrap();
    insert_source(session, "case-a", "physical", "P", "raw", "p.raw").unwrap();
    insert_source(session, "case-b", "source-b", "B", "raw", "b.raw").unwrap();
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
    version_with_parents(vec![parent], events, mapping)
}

fn version_with_parents(
    parents: Vec<SourceRevisionRef>,
    events: u64,
    mapping: String,
) -> StorageObjectVersion {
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
        parents,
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
