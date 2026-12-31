use domain::structure::{
    AcquisitionId, DigestVerification, SourceRevisionContent, SourceRevisionRef,
};
use persistence_sqlite::{
    repositories::{CaseRepo, SourceRevisionRepo},
    test_fixtures::{self as metadata, insert_case, insert_source},
    CaseWriteAccess, CaseWriteSession, DbError,
};

fn setup() -> CaseWriteSession {
    let session = CaseWriteSession::open_in_memory().unwrap();
    session.run_migrations().unwrap();
    insert_case(&session, "case-a", "A").unwrap();
    insert_case(&session, "case-b", "B").unwrap();
    insert_source(&session, "case-a", "source-a", "A", "raw", "a.raw").unwrap();
    insert_source(&session, "case-b", "source-b", "B", "raw", "b.raw").unwrap();
    session
}

fn content() -> SourceRevisionContent {
    SourceRevisionContent::captured(
        AcquisitionId("acquisition-a".into()),
        4096,
        Some("metadata-a".into()),
        "a".repeat(64),
    )
}

#[test]
fn exact_revision_queries_preserve_history_and_enforce_the_registered_case() {
    let conn = setup();
    let repository = SourceRevisionRepo::new(&conn);
    let original = content();
    let first = repository
        .bind("case-a", "source-a", &original, true)
        .unwrap();
    assert_eq!(repository.current_content(&first).unwrap(), original);
    let mut replacement = original.clone();
    replacement.metadata_identity = Some("revised-metadata".into());
    let second = repository
        .bind("case-a", "source-a", &replacement, true)
        .unwrap();
    assert!(matches!(
        repository.current_content(&first),
        Err(DbError::SourceRevisionChanged)
    ));
    assert_eq!(repository.current_content(&second).unwrap(), replacement);
    assert_eq!(repository.find_revision(&first).unwrap(), Some(original));
    assert_eq!(
        repository.find_revision(&second).unwrap(),
        Some(replacement)
    );
    let mut unavailable = second.clone();
    unavailable.revision += 1;
    assert!(repository.find_revision(&unavailable).unwrap().is_none());
    unavailable = first;
    unavailable.case_id = "case-b".into();
    assert!(repository.find_revision(&unavailable).is_err());
}

#[test]
fn parent_acquisitions_use_registered_identity_deduplicate_and_reject_stale_revisions() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let first = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let second = repo.bind("case-b", "source-b", &content(), true).unwrap();
    assert_eq!(
        repo.acquisition_ids(&[first.clone(), second]).unwrap(),
        vec![AcquisitionId("acquisition-a".into())]
    );
    let mut replacement = content();
    replacement.acquisition_id = AcquisitionId("acquisition-replacement".into());
    let current = repo.bind("case-a", "source-a", &replacement, true).unwrap();
    assert!(repo.acquisition_ids(&[first]).is_err());
    assert_eq!(
        repo.acquisition_ids(&[current]).unwrap(),
        vec![AcquisitionId("acquisition-replacement".into())]
    );
}

#[test]
fn immutable_revision_reuses_identical_facts_and_rejects_stale_reference() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let original = repo.bind("case-a", "source-a", &content(), true).unwrap();
    assert_eq!(original.revision, 1);
    let (_, persisted) = repo.current("case-a", "source-a").unwrap();
    assert_eq!(persisted.acquisition_id.0, "acquisition-a");
    assert_eq!(
        persisted.logical_sha256_status,
        DigestVerification::Verified
    );
    assert_eq!(
        repo.bind("case-a", "source-a", &content(), false).unwrap(),
        original
    );
    let mut changed = content();
    changed.logical_sha256 = Some("b".repeat(64));
    assert!(repo.bind("case-a", "source-a", &changed, false).is_err());
    let next = repo.bind("case-a", "source-a", &changed, true).unwrap();
    assert_eq!(next.revision, 2);
    assert!(repo.require_current(&original).is_err());
    repo.require_current(&next).unwrap();
    assert!(metadata::attempt_source_revision_content_update(&conn).is_err());
}

#[test]
fn case_boundary_and_invalid_range_or_digest_are_rejected() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    assert!(repo.bind("case-b", "source-a", &content(), true).is_err());
    assert!(repo.bind("case-a", "missing", &content(), true).is_err());
    let first = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let mut wrong_case = first.clone();
    wrong_case.case_id = "case-b".into();
    assert!(repo.require_current(&wrong_case).is_err());
    let mut invalid_digest = content();
    invalid_digest.logical_sha256 = Some("x".repeat(64));
    assert!(repo
        .bind("case-a", "source-a", &invalid_digest, true)
        .is_err());
    let mut inconsistent = content();
    inconsistent.logical_sha256_status = DigestVerification::Missing;
    assert!(repo
        .bind("case-a", "source-a", &inconsistent, true)
        .is_err());
    let second = repo.bind("case-b", "source-b", &content(), true).unwrap();
    assert_eq!(second.revision, 1);
    assert_ne!(first, second);
    assert!(repo
        .require_current(&SourceRevisionRef {
            revision: 0,
            ..first
        })
        .is_err());
}

#[test]
fn sibling_logical_volumes_share_the_same_physical_root_across_multiple_layers() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let disk = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let mut members = Vec::new();
    for name in ["left", "right"] {
        let mut parent = disk.clone();
        for layer in ["partition", "volume"] {
            let id = format!("{layer}-{name}");
            insert_source(&conn, "case-a", &id, name, "lvm_logical_volume", &id).unwrap();
            let child = repo
                .bind(
                    "case-a",
                    &id,
                    &SourceRevisionContent::derived(AcquisitionId(id.clone()), 1024, id.clone()),
                    true,
                )
                .unwrap();
            repo.bind_inputs("case-a", &id, &[parent]).unwrap();
            parent = child;
        }
        let roots = repo.storage_roots(&parent).unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].capture.source, disk);
        assert_eq!(roots[0].capture.acquisition_id, content().acquisition_id);
        members.push(domain::structure::StorageMember {
            source: parent,
            device_id: name.into(),
            slot: Some(members.len() as u64),
            role: "md".into(),
            range: Some(domain::structure::ByteRange::new(0, 1024).unwrap()),
            native_version: "7".into(),
            roots,
            expected_members: Some(2),
        });
    }
    let mut inventory = domain::structure::StorageInventory {
        protection: vec![],
        missing_devices: Default::default(),
        kind: "md_raid".into(),
        native_id: "array".into(),
        members,
    };
    assert!(inventory.missing_slots().is_empty());
    assert_eq!(
        inventory.assess_domains().shared_roots,
        [disk.source_id.clone()].into()
    );
    for (member, id) in inventory.members.iter_mut().zip(["disk-b", "disk-c"]) {
        insert_source(&conn, "case-a", id, id, "raw", id).unwrap();
        let source = repo.bind("case-a", id, &content(), true).unwrap();
        member.roots.extend(repo.storage_roots(&source).unwrap());
    }
    let copies = domain::structure::ProtectionGroup {
        slots: vec![0, 1],
        required: 1,
        ..Default::default()
    };
    let dup = domain::structure::ProtectionGroup {
        slots: vec![1, 1],
        ..copies.clone()
    };
    let mut third = inventory.members[0].clone();
    third.slot = Some(2);
    third
        .roots
        .retain(|root| root.capture.source.source_id == "disk-b");
    inventory.members.push(third);
    let parity = domain::structure::ProtectionGroup {
        slots: vec![0, 1, 2],
        required: 2,
        placement_domains: vec!["rack-a".into(), "rack-b".into(), "rack-a".into()],
        ..Default::default()
    };
    inventory.protection = vec![copies, dup, parity];
    let domains = inventory.assess_domains();
    assert_eq!(domains.groups.len(), 3);
    assert_eq!(
        domains.shared_roots,
        ["source-a".into(), "disk-b".into(), "disk-c".into()].into()
    );
    let risk = &domains.groups[0];
    assert_eq!(risk.shared_roots, [disk.source_id.clone()].into());
    assert_eq!(risk.lost_on_failure, risk.shared_roots);
    let risk = &domains.groups[1];
    assert_eq!(risk.available, 2);
    assert_eq!(risk.shared_roots, [disk.source_id, "disk-c".into()].into());
    assert_eq!(risk.lost_on_failure, risk.shared_roots);
    let risk = &domains.groups[2];
    assert_eq!(risk.shared_placement, ["rack-a".into()].into());
    assert_eq!(
        risk.lost_on_failure,
        ["source-a".into(), "disk-b".into()].into()
    );
    inventory.protection.truncate(1);
    inventory.protection[0].slots = vec![1, 2];
    assert!(inventory.assess_domains().shared_roots.is_empty());
    inventory.members.pop();
    inventory.protection.clear();
    inventory.members[0].role = "lv:left".into();
    let mut second_extent = inventory.members[0].clone();
    second_extent.source.source_id = "another-pv".into();
    second_extent
        .roots
        .retain(|r| r.capture.source.source_id == "disk-b");
    inventory.members.push(second_extent);
    assert_eq!(inventory.state(), "candidate");
    assert!(!inventory.assess_domains().shared_roots.contains("disk-b"));
    inventory
        .protection
        .push(domain::structure::ProtectionGroup {
            slots: vec![0, 1],
            required: 1,
            ..Default::default()
        });
    let domains = inventory.assess_domains();
    assert_eq!(domains.groups[0].available, 2);
    assert!(!domains.shared_roots.contains("disk-b"));
    inventory.members[2].role = "lv:another".into();
    assert_eq!(inventory.state(), "conflict");
}

#[test]
fn only_verified_container_copies_share_a_root_across_acquisitions() {
    use domain::structure::{StorageInventory, StorageMember};
    use sha2::{Digest, Sha256};

    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let image = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/raw/tiny.raw");
    let bytes = std::fs::read(&image).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let directory = tempfile::tempdir().unwrap();
    let mut inventory = StorageInventory {
        protection: vec![],
        missing_devices: Default::default(),
        kind: "ceph".into(),
        native_id: "fsid".into(),
        members: Vec::new(),
    };
    for (id, status) in [
        ("original", DigestVerification::Verified),
        ("recorded", DigestVerification::Recorded),
        ("copy", DigestVerification::Verified),
    ] {
        let path = directory.path().join(format!("{id}.raw"));
        std::fs::copy(&image, &path).unwrap();
        insert_source(&conn, "case-a", id, id, "raw", path.to_str().unwrap()).unwrap();
        let mut revision =
            SourceRevisionContent::observed(AcquisitionId(id.into()), bytes.len() as u64, None);
        let actual = format!("{:x}", Sha256::digest(std::fs::read(path).unwrap()));
        assert_eq!(actual, digest);
        revision.container_sha256 = Some(actual);
        revision.container_sha256_status = status;
        let source = repo.bind("case-a", id, &revision, true).unwrap();
        inventory.members.push(StorageMember {
            roots: repo.storage_roots(&source).unwrap(),
            source,
            device_id: id.into(),
            slot: Some(inventory.members.len() as u64),
            role: "osd".into(),
            range: None,
            native_version: "1".into(),
            expected_members: None,
        });
    }
    assert_eq!(
        inventory.assess_domains().shared_roots,
        ["original".into(), "copy".into()].into()
    );
}

#[test]
fn fixed_inputs_reject_rebinding_cycles_and_parent_changes() {
    let conn = setup();
    insert_source(&conn, "case-a", "derived", "D", "md_raid", "array.json").unwrap();
    let repo = SourceRevisionRepo::new(&conn);
    let parent = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let derived = repo.bind("case-a", "derived", &content(), true).unwrap();
    repo.bind_inputs("case-a", "derived", std::slice::from_ref(&parent))
        .unwrap();
    repo.bind_inputs("case-a", "derived", std::slice::from_ref(&parent))
        .unwrap();
    assert_eq!(
        repo.inputs("case-a", "derived").unwrap(),
        vec![parent.clone()]
    );
    assert!(repo.bind_inputs("case-a", "source-a", &[derived]).is_err());
    let mut changed = content();
    changed.logical_sha256 = Some("b".repeat(64));
    let updated = repo.bind("case-a", "source-a", &changed, true).unwrap();
    assert!(repo.require_current_inputs("case-a", "derived").is_err());
    assert!(repo.bind_inputs("case-a", "derived", &[updated]).is_err());
    metadata::delete_source_record(&conn, "source-a").unwrap();
    assert!(repo.require_current_inputs("case-a", "derived").is_err());
    assert!(insert_source(&conn, "case-a", "source-a", "A", "raw", "a.raw").is_err());
    assert_eq!(metadata::structure_view_input_count(&conn).unwrap(), 1);
    CaseRepo::new(&conn)
        .delete(&domain::CaseId("case-a".into()))
        .unwrap();
    assert_eq!(metadata::structure_view_input_count(&conn).unwrap(), 0);
}

#[test]
fn derivation_parents_returns_multi_parent_ownership_with_names_and_kinds() {
    let conn = setup();
    insert_source(&conn, "case-a", "pv-a", "PV Disk A", "raw", "a.raw").unwrap();
    insert_source(&conn, "case-a", "pv-b", "PV Disk B", "raw", "b.raw").unwrap();
    insert_source(
        &conn,
        "case-a",
        "lvm",
        "LVM vg0/root",
        "lvm_logical_volume",
        "lvm.json",
    )
    .unwrap();
    let repo = SourceRevisionRepo::new(&conn);
    let parent_a = repo.bind("case-a", "pv-a", &content(), true).unwrap();
    let parent_b = repo.bind("case-a", "pv-b", &content(), true).unwrap();
    repo.bind_inputs("case-a", "lvm", &[parent_a, parent_b])
        .unwrap();
    let rows = repo.derivation_parents("case-a").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].derived_source_id, "lvm");
    assert_eq!(rows[0].parent_source_id, "pv-a");
    assert_eq!(rows[0].parent_name, "PV Disk A");
    assert_eq!(rows[1].parent_source_id, "pv-b");
    assert_eq!(rows[1].parent_name, "PV Disk B");
}

fn source_revision(conn: &(impl CaseWriteAccess + ?Sized), source_id: &str) -> SourceRevisionRef {
    insert_source(conn, "case-a", source_id, source_id, "raw", source_id).unwrap();
    SourceRevisionRepo::new(conn)
        .bind("case-a", source_id, &content(), true)
        .unwrap()
}

#[test]
fn stale_ancestor_invalidates_descendants_and_preserves_unrelated_branch() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let physical = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let middle = source_revision(&conn, "middle");
    let derived = source_revision(&conn, "derived");
    let unrelated = source_revision(&conn, "unrelated");
    let other_parent = source_revision(&conn, "other-parent");
    repo.bind_inputs("case-a", "middle", &[physical]).unwrap();
    repo.bind_inputs("case-a", "derived", std::slice::from_ref(&middle))
        .unwrap();
    repo.bind_inputs("case-a", "unrelated", &[other_parent])
        .unwrap();
    repo.require_current(&derived).unwrap();
    repo.require_current_inputs("case-a", "derived").unwrap();
    let mut replacement = content();
    replacement.logical_sha256 = Some("b".repeat(64));
    repo.bind("case-a", "source-a", &replacement, true).unwrap();
    assert!(repo.require_current(&middle).is_err());
    assert!(repo.require_current(&derived).is_err());
    assert!(matches!(
        repo.current_content(&derived),
        Err(DbError::SourceRevisionChanged)
    ));
    assert!(repo.storage_roots(&derived).is_err());
    assert!(repo.dependency_revisions(&derived).is_err());
    assert!(repo.require_current_inputs("case-a", "derived").is_err());
    repo.require_current(&unrelated).unwrap();
    repo.require_current_inputs("case-a", "unrelated").unwrap();
    let next = source_revision(&conn, "next");
    assert!(repo
        .bind_inputs("case-a", &next.source_id, &[derived])
        .is_err());
}

#[test]
fn shared_ancestor_dag_is_valid_and_mixed_revisions_are_rejected() {
    let conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    let physical = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let left = source_revision(&conn, "left");
    let right = source_revision(&conn, "right");
    let derived = source_revision(&conn, "derived");
    repo.bind_inputs("case-a", "left", std::slice::from_ref(&physical))
        .unwrap();
    repo.bind_inputs("case-a", "right", std::slice::from_ref(&physical))
        .unwrap();
    repo.bind_inputs("case-a", "derived", &[left.clone(), right.clone()])
        .unwrap();
    repo.require_current_inputs("case-a", "derived").unwrap();
    assert_eq!(
        repo.dependency_revisions(&derived).unwrap(),
        [derived, left, right, physical]
    );
    let mut replacement = content();
    replacement.logical_sha256 = Some("b".repeat(64));
    let updated = repo.bind("case-a", "source-a", &replacement, true).unwrap();
    source_revision(&conn, "new-branch");
    repo.bind_inputs("case-a", "new-branch", &[updated])
        .unwrap();
    metadata::insert_unchecked_structure_view_input(&conn, "derived", "new-branch", 1).unwrap();
    assert!(repo.require_current_inputs("case-a", "derived").is_err());
}

#[test]
fn persisted_cycles_cross_case_and_missing_ancestors_are_rejected() {
    let mut conn = setup();
    let repo = SourceRevisionRepo::new(&conn);
    source_revision(&conn, "first");
    source_revision(&conn, "second");
    metadata::insert_unchecked_structure_view_input(&conn, "first", "second", 1).unwrap();
    metadata::insert_unchecked_structure_view_input(&conn, "second", "first", 1).unwrap();
    assert!(repo.require_current_inputs("case-a", "first").is_err());
    let foreign = repo.bind("case-b", "source-b", &content(), true).unwrap();
    source_revision(&conn, "foreign-middle");
    let error = metadata::insert_unchecked_structure_view_input(
        &conn,
        "foreign-middle",
        &foreign.source_id,
        foreign.revision,
    )
    .unwrap_err();
    assert!(metadata::is_constraint_failure(&error));
    assert!(repo.inputs("case-a", "foreign-middle").unwrap().is_empty());
    let parent = repo.bind("case-a", "source-a", &content(), true).unwrap();
    let middle = source_revision(&conn, "missing-middle");
    source_revision(&conn, "missing-root");
    repo.bind_inputs("case-a", "missing-middle", &[parent])
        .unwrap();
    repo.bind_inputs("case-a", "missing-root", &[middle])
        .unwrap();
    let rollback = conn.with_immediate_tx::<(), DbError>(|transaction| {
        metadata::delete_source_record(transaction, "source-a")?;
        assert!(SourceRevisionRepo::new(transaction)
            .require_current_inputs("case-a", "missing-root")
            .is_err());
        Err(DbError::SourceRevisionChanged)
    });
    assert!(matches!(rollback, Err(DbError::SourceRevisionChanged)));
}

#[test]
fn ancestor_depth_limit_counts_longest_real_path_in_shared_dag() {
    let mut conn = setup();
    conn.with_immediate_tx::<_, DbError>(|transaction| {
        for index in 0..67 {
            source_revision(transaction, &format!("node-{index:03}"));
        }
        for index in 0..66 {
            metadata::insert_unchecked_structure_view_input(
                transaction,
                &format!("node-{index:03}"),
                &format!("node-{:03}", index + 1),
                1,
            )?;
        }
        metadata::insert_unchecked_structure_view_input(transaction, "node-000", "node-066", 1)?;
        let repo = SourceRevisionRepo::new(transaction);
        repo.require_current_inputs("case-a", "node-002")?;
        for source in ["node-001", "node-000"] {
            assert!(matches!(
                repo.require_current_inputs("case-a", source),
                Err(DbError::SourceDependencyLimit {
                    resource: domain::structure::ResourceKind::DependencyDepth,
                    required: 65,
                    limit: 64,
                })
            ));
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn ancestor_graph_rejects_excess_unique_nodes_and_edges() {
    let mut conn = setup();
    conn.with_immediate_tx::<_, DbError>(|transaction| {
        source_revision(transaction, "wide-root");
        for index in 0..1024 {
            let source_id = format!("wide-{index:04}");
            source_revision(transaction, &source_id);
            metadata::insert_unchecked_structure_view_input(
                transaction,
                "wide-root",
                &source_id,
                1,
            )?;
        }
        assert!(matches!(
            SourceRevisionRepo::new(transaction).require_current_inputs("case-a", "wide-root"),
            Err(DbError::SourceDependencyLimit {
                resource: domain::structure::ResourceKind::MappingNodes,
                required: 1025,
                limit: 1024,
            })
        ));
        metadata::delete_structure_view_input(transaction, "wide-root", "wide-1023")?;
        SourceRevisionRepo::new(transaction).require_current_inputs("case-a", "wide-root")?;
        source_revision(transaction, "edge-root");
        for index in 0..64 {
            source_revision(transaction, &format!("edge-leaf-{index:02}"));
        }
        for branch in 0..66 {
            let branch_id = format!("edge-branch-{branch:02}");
            source_revision(transaction, &branch_id);
            metadata::insert_unchecked_structure_view_input(
                transaction,
                "edge-root",
                &branch_id,
                1,
            )?;
            for leaf in 0..64 {
                metadata::insert_unchecked_structure_view_input(
                    transaction,
                    &branch_id,
                    &format!("edge-leaf-{leaf:02}"),
                    1,
                )?;
            }
        }
        assert!(matches!(
            SourceRevisionRepo::new(transaction).require_current_inputs("case-a", "edge-root"),
            Err(DbError::SourceDependencyLimit {
                resource: domain::structure::ResourceKind::DependencyEdges,
                required: 4097,
                limit: 4096,
            })
        ));
        for branch in 62..66 {
            metadata::delete_structure_view_input(
                transaction,
                "edge-root",
                &format!("edge-branch-{branch:02}"),
            )?;
        }
        SourceRevisionRepo::new(transaction).require_current_inputs("case-a", "edge-root")?;
        Ok(())
    })
    .unwrap();
}
