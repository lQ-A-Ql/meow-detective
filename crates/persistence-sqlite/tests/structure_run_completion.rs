use std::collections::BTreeSet;

use domain::structure::{
    canonical_blake3, canonical_identity_digest, AcquisitionId, ActivityState, ActivitySubject,
    ByteCoverage, ByteRange, CapabilityKind, OrderingRequirement, ReadPriority, RunKey, RunOwner,
    RunRequestEnvelope, RunState, SnapshotAnalysisReceipt, SourceCaptureRef, SourceRevisionContent,
    StructureAttemptRef, StructureGoal, StructureRequest, StructureResourcePolicy,
    StructureSubmission, TargetCoverage, TargetFailure, TargetResult, TargetSelector, TargetStatus,
    VersionSelection, WorkIdentity,
};
use persistence_sqlite::{
    repositories::{
        ActivityRecord, RunActivityRegistration, RunActivityUpdate, RunCheckpoint, RunRegistration,
        RunRepoError, SourceRevisionRepo, StoredStructureReceipt, StructureReceiptRepo,
        StructureReceiptScope, StructureRunRepo,
    },
    test_fixtures::{insert_case, insert_source, target_result_count},
    CaseWriteSession,
};
use serde_json::json;

fn target(view: &str) -> TargetSelector {
    TargetSelector::Block {
        view_id: view.into(),
        range: ByteRange::new(0, 4).unwrap(),
    }
}

fn setup(selected: &[TargetSelector]) -> (CaseWriteSession, RunOwner) {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "completion").unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: "case".into(),
            run_id: "run".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let submission = StructureSubmission::from_registered(&StructureRequest {
        case_id: owner.key.case_id.clone(),
        source_scope: vec![source_capture(&connection, &owner.key.case_id)],
        targets: selected.to_vec(),
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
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
    let registration = RunRegistration {
        owner: owner.clone(),
        client_request_key: "submission".into(),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "runtime".into(),
        policy_version: "policy".into(),
        job_id: None,
    };
    let repository = StructureRunRepo::new(&connection);
    repository.create(&registration).unwrap();
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    (connection, owner)
}

fn coverage(verified: bool) -> TargetCoverage {
    let range = ByteRange::new(0, 4).unwrap();
    TargetCoverage::Bytes(ByteCoverage {
        target_size: 4,
        requested: vec![range],
        verified: if verified { vec![range] } else { vec![] },
        native_holes: vec![],
        unknown: if verified { vec![] } else { vec![range] },
        unreadable: vec![],
    })
}

#[test]
fn source_retirement_finds_the_run_through_transitive_view_inputs() {
    let (connection, owner) = setup(&[]);
    let repository = StructureRunRepo::new(&connection);
    let run = repository.get(&owner.key).unwrap().unwrap();
    let submission: StructureSubmission =
        serde_json::from_value(run.registration.request.payload).unwrap();
    let parent = source_capture(&connection, "case");
    let middle = source_capture(&connection, "case");
    let revisions = SourceRevisionRepo::new(&connection);
    revisions
        .bind_inputs(
            "case",
            &middle.source.source_id,
            std::slice::from_ref(&parent.source),
        )
        .unwrap();
    revisions
        .bind_inputs("case", submission.inputs[0].source_id(), &[middle.source])
        .unwrap();
    let runs = repository
        .list_active_runs_for_source("case", &parent.source.source_id, 10)
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].registration.owner, owner);
    assert!(repository
        .list_active_runs_for_source("case", "independent", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn candidate_history_deduplicates_runs_and_invalidates_on_ancestor_change() {
    use domain::structure::StorageMember;
    use persistence_sqlite::repositories::StorageObjectRepo;
    let (connection, owner) = setup(&[]);
    let parent = source_capture(&connection, "case");
    let source = source_capture(&connection, "case");
    let revisions = SourceRevisionRepo::new(&connection);
    revisions
        .bind_inputs(
            "case",
            &source.source.source_id,
            std::slice::from_ref(&parent.source),
        )
        .unwrap();
    let repository = StorageObjectRepo::new(&connection);
    let member = StorageMember {
        source: source.source,
        device_id: "disk-0".into(),
        slot: Some(0),
        role: "md".into(),
        range: Some(ByteRange::new(0, 4).unwrap()),
        native_version: "1".into(),
        roots: revisions.storage_roots(&parent.source).unwrap(),
        expected_members: Some(2),
    };
    for receipt in ["first", "second"] {
        repository
            .record_member(&owner, "md_raid", "array", &member, receipt)
            .unwrap();
        repository.record_candidates(&owner).unwrap();
    }
    let list = |history| {
        repository
            .list_storage_objects("case", None, history, None)
            .unwrap()
    };
    let candidates = list(false);
    assert_eq!(candidates.objects.len(), 1);
    let entry = &candidates.objects[0];
    assert_eq!(entry.state, "missing");
    assert_eq!(entry.inventory.missing_slots(), [1]);
    assert_eq!(entry.evidence_ids, ["first", "second"]);
    revisions
        .bind(
            "case",
            &parent.source.source_id,
            &SourceRevisionContent::observed(parent.acquisition_id, 8, None),
            true,
        )
        .unwrap();
    assert!(list(false).objects.is_empty());
    let history = list(true);
    assert_eq!(history.objects.len(), 1);
    assert_eq!(history.objects[0].state, "invalidated");
    assert!(history.objects[0].publication_sources.is_empty());
}

#[test]
fn planned_storage_is_case_bound_unpublished_and_keeps_exact_ranges() {
    use domain::structure::{StorageInventory, StorageMember, StorageProposal};
    use persistence_sqlite::repositories::StorageObjectRepo;
    let (connection, owner) = setup(&[]);
    let capture = source_capture(&connection, "case");
    let repository = StorageObjectRepo::new(&connection);
    let range = ByteRange::new(1, 3).unwrap();
    let member = StorageMember {
        source: capture.source.clone(),
        device_id: "pv0".into(),
        slot: None,
        role: "pv".into(),
        range: Some(range),
        native_version: "7".into(),
        roots: SourceRevisionRepo::new(&connection)
            .storage_roots(&capture.source)
            .unwrap(),
        expected_members: None,
    };
    let mut inventory = StorageInventory {
        protection: vec![],
        kind: "lvm_logical_volume".into(),
        native_id: "lv".into(),
        members: vec![member],
        missing_devices: Default::default(),
    };
    let proposal = StorageProposal {
        windows: [(capture.source.source_id.clone(), vec![range])].into(),
        captures: vec![capture],
        mapping: canonical_blake3("volume", &inventory).unwrap(),
    };
    let id = proposal.id().unwrap();
    let member_id = repository
        .record_member(
            &owner,
            &inventory.kind,
            &inventory.native_id,
            &inventory.members[0],
            "observed",
        )
        .unwrap();
    let ids = [member_id];
    repository
        .record_inventory(&owner, &inventory, &ids, None, Some(&proposal))
        .unwrap();
    repository.record_candidates(&owner).unwrap();
    let current = repository
        .list_storage_objects("case", None, false, None)
        .unwrap();
    assert_eq!(current.objects.len(), 1);
    assert_eq!(current.objects[0].state, "planned");
    assert_eq!(current.objects[0].version_id, id);
    assert!(current.objects[0].publication_sources.is_empty());
    assert!(repository.proposal("other", &id).unwrap().is_none());
    assert_eq!(repository.proposal("case", &id).unwrap(), Some(proposal));
    inventory.missing_devices.insert("pv1".into());
    repository
        .record_inventory(&owner, &inventory, &ids, None, None)
        .unwrap();
    let history = repository
        .list_storage_objects("case", None, true, None)
        .unwrap();
    assert_eq!(history.objects[0].state, "missing");
    assert_eq!(history.objects[0].inventory, inventory);
    let exact = repository
        .list_storage_objects("case", None, true, Some(&id))
        .unwrap();
    assert_eq!(exact.objects.len(), 1);
    assert_eq!(exact.objects[0].version_id, id);
}

#[test]
fn storage_relation_rebinds_on_publication_and_keeps_historical_version_after_retirement() {
    use domain::investigation::{RelationObservation, StorageReference};
    use domain::structure::{
        NativeObjectId, NativeVersion, RevisionConsistency, StorageInventory, StorageMember,
        StorageObjectVersion, StorageObjectVersionKind,
    };
    use persistence_sqlite::repositories::{
        DataSourceRepo, StorageObjectRecord, StorageObjectRepo, TopologyMembershipRecord,
        TopologyMembershipRepo, TopologyProjectionRepo, TopologyScopeRecord,
    };
    let (connection, owner) = setup(&[]);
    let source = source_capture(&connection, "case");
    let revisions = SourceRevisionRepo::new(&connection);
    let topology = TopologyProjectionRepo::new(&connection);
    let scope = TopologyScopeRecord {
        id: "ceph".into(),
        case_id: "case".into(),
        scope_kind: "ceph".into(),
        name: "Ceph".into(),
        identity_state: "candidate".into(),
        identity_fingerprint: None,
        status: "partial".into(),
        evidence_completeness: "partial".into(),
        diagnostics_json: "[]".into(),
    };
    topology.project_scope(&scope).unwrap();
    let usage = RelationObservation {
        source_id: "osd".into(),
        target_id: "vg:lv".into(),
        role: "consumes_storage".into(),
        source_label: "OSD".into(),
        target_label: "LV".into(),
        confidence: "proven".into(),
        file_id: None,
        version: None,
        observed_at: None,
        storage: Some(StorageReference::LogicalVolume {
            vg: "vg".into(),
            lv: "lv".into(),
        }),
    };
    TopologyMembershipRepo::new(&connection)
        .insert(&TopologyMembershipRecord {
            scope_id: scope.id.clone(),
            data_source_id: source.source.source_id.clone(),
            role: "storage_node".into(),
            member_index: None,
            confidence: "proven".into(),
            provenance_json: json!({
                "sourceRevision":source.source, "relations":[usage],
                "assertionVersionId":canonical_blake3("usage",&usage).unwrap()
            })
            .to_string(),
        })
        .unwrap();
    topology.snapshot_scope(&scope).unwrap();
    let versions = || {
        topology
            .list_snapshots("case", None, false)
            .unwrap()
            .into_iter()
            .flat_map(|snapshot| snapshot.relations)
            .filter_map(|edge| edge.storage_version)
            .collect::<Vec<_>>()
    };
    assert!(versions().is_empty());
    let output = "volume";
    insert_source(
        &connection,
        "case",
        output,
        "LV",
        "lvm_logical_volume",
        "lv",
    )
    .unwrap();
    revisions
        .bind(
            "case",
            output,
            &SourceRevisionContent::derived(AcquisitionId("lv".into()), 4, "lv-version".into()),
            true,
        )
        .unwrap();
    revisions
        .bind_inputs("case", output, std::slice::from_ref(&source.source))
        .unwrap();
    let version = StorageObjectVersion::new(
        NativeObjectId::new("fs-lvm", "lvm.lv_uuid", "lv", "case").unwrap(),
        vec![source.acquisition_id],
        "fs-lvm/1".into(),
        "lv-policy/1".into(),
        canonical_blake3("mapping", &source.source).unwrap(),
        vec![source.source.clone()],
        vec![NativeVersion::LvmCommitted {
            vg_uuid: "vg".into(),
            seqno: 7,
        }],
        RevisionConsistency::Coherent,
        StorageObjectVersionKind::DerivedOutput,
    )
    .unwrap();
    let storage = StorageObjectRepo::new(&connection);
    storage
        .insert_if_absent(&StorageObjectRecord {
            id: version.storage_object_id.clone(),
            case_id: "case".into(),
            object_kind: "logical_volume".into(),
            name: "LV".into(),
            identity_state: "proven".into(),
            status: "discovered".into(),
            provenance_json: json!({"vgUuid":"vg","lvUuid":"lv"}).to_string(),
        })
        .unwrap();
    storage.bind_version("case", output, &version).unwrap();
    let member = StorageMember {
        roots: revisions.storage_roots(&source.source).unwrap(),
        source: source.source,
        device_id: "pv0".into(),
        slot: None,
        role: "pv".into(),
        range: None,
        native_version: "7".into(),
        expected_members: None,
    };
    let key = storage
        .record_member(&owner, "lvm_logical_volume", "lv", &member, "lv-receipt")
        .unwrap();
    let inventory = StorageInventory {
        kind: "lvm_logical_volume".into(),
        native_id: "lv".into(),
        members: vec![member],
        missing_devices: Default::default(),
        protection: vec![],
    };
    storage
        .record_inventory(&owner, &inventory, &[key], Some(&version), None)
        .unwrap();
    topology
        .refresh_storage_relations("case", &[output])
        .unwrap();
    assert!(versions().is_empty());
    DataSourceRepo::new(&connection)
        .update_import_state(&domain::DataSourceId(output.into()), "ready", None)
        .unwrap();
    topology
        .refresh_storage_relations("case", &["other"])
        .unwrap();
    assert!(versions().is_empty());
    topology
        .refresh_storage_relations("case", &[output])
        .unwrap();
    assert_eq!(versions().as_slice(), std::slice::from_ref(&version.id.0));
    DataSourceRepo::new(&connection)
        .delete_cascade_with_audit(&domain::DataSourceId(output.into()), "retired volume")
        .unwrap();
    assert!(versions().is_empty());
    assert_eq!(
        topology.list_snapshots("case", None, false).unwrap().len(),
        1
    );
    let history = topology.list_snapshots("case", None, true).unwrap();
    assert_eq!(history.len(), 2);
    assert!(history[0]
        .relations
        .iter()
        .any(|edge| edge.storage_version.as_ref() == Some(&version.id.0)));
    let page = storage
        .list_storage_objects("case", None, true, Some(&version.id.0))
        .unwrap();
    assert_eq!(page.objects[0].state, "retired");
}

#[test]
fn ceph_pool_preserves_shard_placement_without_duplicate_candidates_or_false_loss() {
    use domain::structure::{ProtectionGroup, StorageInventory, StorageMember};
    use persistence_sqlite::repositories::StorageObjectRepo;
    let (connection, owner) = setup(&[]);
    let repo = StorageObjectRepo::new(&connection);
    let source = source_capture(&connection, "case").source;
    let osd = StorageMember {
        roots: SourceRevisionRepo::new(&connection)
            .storage_roots(&source)
            .unwrap(),
        source,
        device_id: "osd-1".into(),
        slot: Some(1),
        role: "osd".into(),
        range: None,
        native_version: "epoch-17".into(),
        expected_members: None,
    };
    let key = repo
        .record_member(&owner, "ceph_pool", "fsid:8", &osd, "pool-receipt")
        .unwrap();
    let inventory = StorageInventory {
        kind: "ceph_pool".into(),
        native_id: "fsid:8".into(),
        members: vec![osd],
        missing_devices: ["osd.2".into(), "osd.3".into()].into(),
        protection: vec![ProtectionGroup {
            layout: "EC 2+1 · CRUSH 5".into(),
            slots: vec![3, 2, 1],
            required: 2,
            pg: Some(0),
            epoch: Some(17),
            placement_level: Some("host".into()),
            placement_domains: vec!["a".into(), "b".into(), "a".into()],
            ..Default::default()
        }],
    };
    repo.record_inventory(&owner, &inventory, &[key], None, None)
        .unwrap();
    repo.record_candidates(&owner).unwrap();
    let page = repo.list_storage_objects("case", None, true, None).unwrap();
    assert_eq!(page.objects.len(), 1);
    let row = &page.objects[0];
    assert_eq!(row.inventory, inventory);
    assert_eq!(row.state, "missing");
    let domains = row.inventory.assess_domains();
    let risk = &domains.groups[0];
    assert_eq!(risk.available, 1);
    assert_eq!(risk.shared_placement, ["a".into()].into());
    assert!(risk.lost_on_failure.is_empty());
}

#[test]
fn a_more_complete_inventory_supersedes_subsets_but_not_conflicting_md_events() {
    use domain::structure::StorageMember;
    use persistence_sqlite::repositories::StorageObjectRepo;
    let (connection, owner) = setup(&[]);
    let repository = StorageObjectRepo::new(&connection);
    let list = |history| {
        repository
            .list_storage_objects("case", None, history, None)
            .unwrap()
            .objects
    };
    for (slot, events) in [(0, "23"), (1, "23"), (2, "24")] {
        let source = source_capture(&connection, "case").source;
        let receipt = format!("receipt-{slot}");
        let member = StorageMember {
            roots: SourceRevisionRepo::new(&connection)
                .storage_roots(&source)
                .unwrap(),
            source,
            device_id: format!("member-{slot}"),
            slot: Some(slot),
            role: "md".into(),
            range: Some(ByteRange::new(0, 4).unwrap()),
            native_version: events.into(),
            expected_members: Some(3),
        };
        repository
            .record_member(&owner, "md_raid", "native-array", &member, &receipt)
            .unwrap();
        repository.record_candidates(&owner).unwrap();
        if slot == 1 {
            let current = list(false);
            assert_eq!(current.len(), 1);
            assert_eq!(current[0].inventory.missing_slots(), [2]);
        }
    }
    let current = list(false);
    assert_eq!(current.len(), 2);
    assert_eq!(current[0].state, "conflict");
    assert_eq!(current[0].inventory.members.len(), 3);
    assert_eq!(current[1].state, "missing");
    assert!(current
        .iter()
        .all(|row| row.current && row.history_count == 1));
    let history = list(true);
    assert_eq!(history.len(), 3);
    assert!(!history[2].current);
    for row in &history {
        let exact = repository
            .list_storage_objects("case", None, true, Some(&row.version_id))
            .unwrap();
        assert_eq!(exact.objects.len(), 1);
        assert_eq!(exact.objects[0].sequence, row.sequence);
        assert_eq!(exact.objects[0].current, row.current);
        assert_eq!(exact.objects[0].history_count, 1);
    }
    let page = repository
        .list_storage_objects("case", Some(current[1].sequence), true, None)
        .unwrap();
    assert_eq!(page.objects.len(), 1);
    assert_eq!(page.objects[0].history_count, 1);
}

#[test]
fn discovery_budget_counts_distinct_views_per_parent_and_charges_each_execution() {
    use domain::structure::{InputSetMember, InputSetRevision, ResourceKind};
    let (connection, owner) = setup(&[]);
    let run = StructureRunRepo::new(&connection);
    assert!(run.discovery_usage(&owner.key).unwrap().is_none());
    let new_parent = || {
        let capture = source_capture(&connection, "case");
        InputSetRevision::new(
            "publish",
            "policy",
            vec![InputSetMember {
                capability_id: format!("native-view-{}", capture.source.source_id),
                capture,
            }],
        )
        .unwrap()
    };
    let parent = new_parent();
    for i in 0..256 {
        run.admit_discovery(&owner, Some((&format!("view-{i}"), &parent)))
            .unwrap();
    }
    assert!(matches!(
        run.admit_discovery(&owner, Some(("next", &parent))),
        Err(persistence_sqlite::DbError::SourceDependencyLimit {
            resource: ResourceKind::ChildViews,
            required: 257,
            limit: 256
        })
    ));
    for group in 1..16 {
        let other = new_parent();
        for i in 0..256 {
            run.admit_discovery(&owner, Some((&format!("view-{group}-{i}"), &other)))
                .unwrap();
        }
    }
    assert!(matches!(
        run.admit_discovery(&owner, Some(("another-view", &new_parent()))),
        Err(persistence_sqlite::DbError::SourceDependencyLimit {
            resource: ResourceKind::DerivedViews,
            required: 4_097,
            limit: 4_096,
        })
    ));
    run.admit_discovery(&owner, Some(("view-0", &parent)))
        .unwrap();
    for _ in 4_097..16_384 {
        run.admit_discovery(&owner, None).unwrap();
    }
    assert!(matches!(
        run.admit_discovery(&owner, None),
        Err(persistence_sqlite::DbError::SourceDependencyLimit {
            resource: ResourceKind::DiscoverySteps,
            required: 16_385,
            limit: 16_384,
        })
    ));
    let usage = run.discovery_usage(&owner.key).unwrap().unwrap();
    assert_eq!((usage.steps, usage.step_limit), (16_384, 16_384));
    assert_eq!((usage.views, usage.view_limit), (4_096, 4_096));
    assert_eq!((usage.max_children, usage.child_limit), (256, 256));
}

fn result(selector: &TargetSelector, verified: bool) -> TargetResult {
    TargetResult {
        target_id: selector.identity().unwrap(),
        status: if verified {
            TargetStatus::Verified
        } else {
            TargetStatus::Failed
        },
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        coverage: coverage(verified),
        evidence_ids: if verified {
            BTreeSet::from(["persisted-range-receipt".into()])
        } else {
            BTreeSet::new()
        },
        error: (!verified).then_some(TargetFailure::IoUnavailable),
    }
}

fn failed_activity(connection: &CaseWriteSession, owner: &RunOwner, selector: &TargetSelector) {
    let work = WorkIdentity {
        operation_id: "verify-range".into(),
        adapter_id: "registered-source".into(),
        adapter_version: "1".into(),
        goal_id: "inventory".into(),
        input_capability_versions: BTreeSet::from(["capture@1".into()]),
        selector_blake3: canonical_blake3("target-selector-v1", selector).unwrap(),
        version_witness_blake3: "a".repeat(64),
        scope_witness_digest: "b".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    };
    let definition = json!({
        "work": work,
        "subject": {"kind": "target", "selector": selector},
        "dependencies": [],
        "stage": "source_freeze",
        "scopeId": "scope",
        "requiredCapabilities": ["block_range"],
        "requestedCoverage": coverage(false),
        "parameters": null,
    });
    let registration = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: owner.key.case_id.clone(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work.key().unwrap(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_blake3: canonical_blake3("structure-activity-definition-v1", &definition)
                .unwrap(),
            input_capability_ids: work.input_capability_versions,
            target_id: selector.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    let repository = StructureRunRepo::new(connection);
    repository
        .register_activities(owner, std::slice::from_ref(&registration))
        .unwrap();
    repository
        .transition_activity(
            owner,
            RunActivityUpdate {
                work_key: &registration.activity.work_key,
                expected: ActivityState::Pending,
                next: ActivityState::Failed,
                receipt: None,
                failure: Some(&TargetFailure::IoUnavailable),
            },
        )
        .unwrap();
}

fn failed_source_activity(connection: &CaseWriteSession, owner: &RunOwner) {
    let subject = domain::structure::ActivitySubject::Source {
        capture: domain::structure::SourceCaptureRef::new(
            domain::structure::SourceRevisionRef {
                case_id: owner.key.case_id.clone(),
                source_id: "registered-source".into(),
                revision: 1,
            },
            domain::structure::AcquisitionId::new("source-acquisition").unwrap(),
        )
        .unwrap(),
    };
    let work = WorkIdentity {
        operation_id: "probe-native-source".into(),
        adapter_id: "native-discovery".into(),
        adapter_version: "1".into(),
        goal_id: "inventory".into(),
        input_capability_versions: BTreeSet::from(["registered-input".into()]),
        selector_blake3: subject.selector_digest().unwrap(),
        version_witness_blake3: "a".repeat(64),
        scope_witness_digest: "b".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    };
    let definition = json!({
        "work":work, "subject":subject, "requestedCoverage":null,
        "dependencies":[], "stage":"bounded_discovery", "scopeId":"scope",
        "requiredCapabilities":["acquired_bytes"], "parameters":{},
    });
    let registration = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: owner.key.case_id.clone(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work.key().unwrap(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_blake3: canonical_blake3("structure-activity-definition-v1", &definition)
                .unwrap(),
            input_capability_ids: work.input_capability_versions,
            target_id: subject.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    let repository = StructureRunRepo::new(connection);
    repository
        .register_activities(owner, std::slice::from_ref(&registration))
        .unwrap();
    repository
        .transition_activity(
            owner,
            RunActivityUpdate {
                work_key: &registration.activity.work_key,
                expected: ActivityState::Pending,
                next: ActivityState::Failed,
                receipt: None,
                failure: Some(&TargetFailure::IoUnavailable),
            },
        )
        .unwrap();
}

fn succeeded_source_activity(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    operation: &str,
    source_complete: Option<bool>,
) -> (String, String) {
    succeeded_source_output(connection, owner, operation, source_complete, None)
}

fn succeeded_source_output(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    operation: &str,
    source_complete: Option<bool>,
    processing_complete: Option<bool>,
) -> (String, String) {
    let capture = source_capture(connection, &owner.key.case_id);
    let source = capture.source.clone();
    let subject = ActivitySubject::Source { capture };
    let work = WorkIdentity {
        operation_id: operation.into(),
        adapter_id: if operation.starts_with("process-") {
            "native-processing".into()
        } else {
            "native-catalog".into()
        },
        adapter_version: "1".into(),
        goal_id: "inventory".into(),
        input_capability_versions: BTreeSet::from(["registered-catalog-input".into()]),
        selector_blake3: subject.selector_digest().unwrap(),
        version_witness_blake3: "a".repeat(64),
        scope_witness_digest: "b".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    };
    let definition = json!({
        "work":work, "subject":subject, "requestedCoverage":null,
        "dependencies":[], "stage":if operation.starts_with("process-") {
            "investigation_analysis"
        } else { "target_planning" }, "scopeId":"scope",
        "requiredCapabilities":["acquired_bytes"], "parameters":{},
    });
    let work_key = work.key().unwrap();
    let registration = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: owner.key.case_id.clone(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work_key.clone(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_blake3: canonical_blake3("structure-activity-definition-v1", &definition)
                .unwrap(),
            input_capability_ids: work.input_capability_versions.clone(),
            target_id: subject.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    let repository = StructureRunRepo::new(connection);
    repository
        .register_activities(owner, &[registration])
        .unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        repository
            .transition_activity(
                owner,
                RunActivityUpdate {
                    work_key: &work_key,
                    expected,
                    next,
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
    }
    let payload = json!({
        "sourceComplete":source_complete,
        "processingComplete":processing_complete,
    });
    let receipt = SnapshotAnalysisReceipt::new(
        source.clone(),
        vec![source.clone()],
        subject.identity().unwrap(),
        work.input_capability_versions,
        "catalog-generation".into(),
        canonical_blake3("source-read-scope-v1", &source).unwrap(),
        canonical_identity_digest("catalog-completion-checkpoint", &payload).unwrap(),
        StructureAttemptRef {
            attempt_id: owner.attempt_id.clone(),
            owner: owner.owner_id.clone(),
        },
        work.adapter_id,
        "1".into(),
    )
    .unwrap();
    connection
        .with_immediate_tx(|transaction| {
            StructureReceiptRepo::new(transaction)
                .insert_in_transaction(
                    &StructureReceiptScope {
                        owner: owner.clone(),
                        source_revision: source,
                    },
                    &StoredStructureReceipt::Snapshot(receipt.clone()),
                )
                .unwrap();
            let pending = StructureRunRepo::new(transaction);
            pending
                .save_checkpoint_in_transaction(
                    owner,
                    &work_key,
                    &RunCheckpoint {
                        checkpoint_id: receipt.id.clone(),
                        payload,
                    },
                )
                .unwrap();
            pending
                .transition_activity_in_transaction(
                    owner,
                    RunActivityUpdate {
                        work_key: &work_key,
                        expected: ActivityState::Running,
                        next: ActivityState::Succeeded,
                        receipt: Some(&receipt.id),
                        failure: None,
                    },
                )
                .unwrap();
            Ok::<_, RunRepoError>(())
        })
        .unwrap();
    (work_key, receipt.id)
}

fn source_capture(connection: &CaseWriteSession, case_id: &str) -> SourceCaptureRef {
    let source_id = format!("catalog-source-{}", uuid::Uuid::new_v4());
    insert_source(
        connection,
        case_id,
        &source_id,
        "catalog source",
        "raw",
        "catalog-source.raw",
    )
    .unwrap();
    let acquisition = AcquisitionId::new("catalog-acquisition").unwrap();
    let source = SourceRevisionRepo::new(connection)
        .bind(
            case_id,
            &source_id,
            &SourceRevisionContent::captured(
                acquisition.clone(),
                4,
                None,
                canonical_identity_digest("catalog-completion-input", &"data").unwrap(),
            ),
            false,
        )
        .unwrap();
    SourceCaptureRef::new(source, acquisition).unwrap()
}

#[test]
fn complete_source_catalog_checkpoint_finishes_inventory_without_target_results() {
    let (mut connection, owner) = setup(&[]);
    succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(true));
    let repository = StructureRunRepo::new(&connection);
    repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .unwrap();
    assert!(repository
        .list_targets(&owner.key, &owner.attempt_id, Default::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn partial_source_catalog_remains_partial_with_other_verified_targets() {
    for verified_target in [false, true] {
        let (mut connection, owner) = setup(&[]);
        succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(false));
        let repository = StructureRunRepo::new(&connection);
        if verified_target {
            repository
                .record_target(&owner, &result(&target("independent-target"), true))
                .unwrap();
        }
        assert!(repository
            .transition(&owner, RunState::Running, RunState::Succeeded)
            .is_err());
        assert!(repository
            .transition(&owner, RunState::Running, RunState::Failed)
            .is_err());
        repository
            .transition(&owner, RunState::Running, RunState::Partial)
            .unwrap();
    }
}

#[test]
fn successful_probe_does_not_supply_a_completed_inventory_source() {
    let (mut connection, owner) = setup(&[]);
    succeeded_source_activity(&mut connection, &owner, "probe-native-source", None);
    let repository = StructureRunRepo::new(&connection);
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Failed)
        .unwrap();
}

#[test]
fn successful_source_catalog_requires_its_receipt_bound_completeness_checkpoint() {
    let (mut connection, owner) = setup(&[]);
    succeeded_source_activity(&mut connection, &owner, "build-source-catalog", None);
    let repository = StructureRunRepo::new(&connection);
    for next in [RunState::Succeeded, RunState::Partial, RunState::Failed] {
        assert!(matches!(
            repository.transition(&owner, RunState::Running, next),
            Err(RunRepoError::Invalid(
                "successful source publication has no completeness checkpoint"
            ))
        ));
    }
}

#[test]
fn explicit_target_completion_does_not_count_source_catalog_as_an_additional_target() {
    let selected = target("explicit");
    let (mut connection, owner) = setup(std::slice::from_ref(&selected));
    succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(false));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&selected, true))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn incomplete_processing_keeps_its_receipt_and_prevents_complete_inventory_or_explicit_success() {
    for explicit in [false, true] {
        let selected = if explicit {
            vec![target("selected")]
        } else {
            vec![]
        };
        let (mut connection, owner) = setup(&selected);
        if explicit {
            StructureRunRepo::new(&connection)
                .record_target(&owner, &result(&selected[0], true))
                .unwrap();
        } else {
            succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(true));
        }
        let (work_key, receipt_id) = succeeded_source_output(
            &mut connection,
            &owner,
            "process-artifacts",
            None,
            Some(false),
        );
        let repository = StructureRunRepo::new(&connection);
        let original = StructureReceiptRepo::new(&connection)
            .get_for_run(&owner, &receipt_id)
            .unwrap();
        assert!(repository
            .transition(&owner, RunState::Running, RunState::Succeeded)
            .is_err());
        repository
            .transition(&owner, RunState::Running, RunState::Partial)
            .unwrap();
        let checkpoint = repository
            .get_checkpoint(&owner.key, &owner.attempt_id, &work_key, &receipt_id)
            .unwrap()
            .unwrap();
        assert_eq!(checkpoint.payload["processingComplete"], false);
        assert!(checkpoint.payload["sourceComplete"].is_null());
        assert_eq!(
            StructureReceiptRepo::new(&connection)
                .get_for_run(&owner, &receipt_id)
                .unwrap(),
            original
        );
        assert_eq!(
            repository
                .list_targets(&owner.key, &owner.attempt_id, Default::default())
                .unwrap()
                .entries
                .len(),
            usize::from(explicit)
        );
    }
}

#[test]
fn complete_processing_is_not_an_extra_import_target_and_allows_explicit_success() {
    for explicit in [false, true] {
        let selected = if explicit {
            vec![target("selected")]
        } else {
            vec![]
        };
        let (mut connection, owner) = setup(&selected);
        succeeded_source_output(&mut connection, &owner, "process-search", None, Some(true));
        let repository = StructureRunRepo::new(&connection);
        if explicit {
            repository
                .record_target(&owner, &result(&selected[0], true))
                .unwrap();
            repository
                .transition(&owner, RunState::Running, RunState::Succeeded)
                .unwrap();
        } else {
            assert!(repository
                .transition(&owner, RunState::Running, RunState::Succeeded)
                .is_err());
            repository
                .transition(&owner, RunState::Running, RunState::Failed)
                .unwrap();
        }
    }
}

#[test]
fn succeeded_native_processing_requires_its_own_completeness_checkpoint() {
    let selected = target("selected");
    let (mut connection, owner) = setup(std::slice::from_ref(&selected));
    succeeded_source_output(&mut connection, &owner, "process-artifacts", None, None);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&selected, true))
        .unwrap();
    assert!(matches!(
        repository.transition(&owner, RunState::Running, RunState::Succeeded),
        Err(RunRepoError::Invalid(
            "successful native processing has no completeness checkpoint"
        ))
    ));
}

#[test]
fn unavailable_source_and_independent_publication_finish_partial_with_historical_success_intact() {
    let (mut connection, owner) = setup(&[]);
    let (unavailable, receipt_id) =
        succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(true));
    let (independent, _) =
        succeeded_source_activity(&mut connection, &owner, "materialize-ceph-rbd", Some(true));
    let repository = StructureRunRepo::new(&connection);
    let original = repository
        .get_checkpoint(&owner.key, &owner.attempt_id, &unavailable, &receipt_id)
        .unwrap()
        .unwrap();
    let receipt = StructureReceiptRepo::new(&connection)
        .get_for_run(&owner, &receipt_id)
        .unwrap()
        .unwrap();
    let failure = TargetFailure::IoUnavailable;
    connection
        .with_immediate_tx(|transaction| {
            let pending = StructureRunRepo::new(transaction);
            assert!(pending
                .record_activity_unavailability_in_transaction(&owner, &unavailable, &failure)
                .unwrap());
            assert!(!pending
                .record_activity_unavailability_in_transaction(&owner, &unavailable, &failure)
                .unwrap());
            assert!(matches!(
                pending.transition_in_transaction(&owner, RunState::Running, RunState::Succeeded),
                Err(RunRepoError::Invalid(
                    "run outcome disagrees with persisted content and input results"
                ))
            ));
            pending
                .transition_in_transaction(&owner, RunState::Running, RunState::Partial)
                .unwrap();
            Ok::<_, RunRepoError>(())
        })
        .unwrap();
    let repository = StructureRunRepo::new(&connection);
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &unavailable)
            .unwrap(),
        Some(failure)
    );
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &independent)
            .unwrap(),
        None
    );
    assert_eq!(
        repository
            .get_checkpoint(&owner.key, &owner.attempt_id, &unavailable, &receipt_id)
            .unwrap(),
        Some(original)
    );
    assert_eq!(
        StructureReceiptRepo::new(&connection)
            .get_for_run(&owner, &receipt_id)
            .unwrap(),
        Some(receipt)
    );
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, Default::default())
        .unwrap();
    assert_eq!(activities.entries.len(), 2);
    assert!(activities.entries.iter().all(|activity| {
        activity.registration.activity.state == ActivityState::Succeeded
            && activity.registration.activity.failure.is_none()
    }));
    assert!(repository
        .list_targets(&owner.key, &owner.attempt_id, Default::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn unavailable_complete_or_partial_source_can_finish_failed_without_rewriting_its_output() {
    for complete in [true, false] {
        let (mut connection, owner) = setup(&[]);
        let (work_key, receipt_id) = succeeded_source_activity(
            &mut connection,
            &owner,
            "build-source-catalog",
            Some(complete),
        );
        connection
            .with_immediate_tx(|transaction| {
                let pending = StructureRunRepo::new(transaction);
                pending
                    .record_activity_unavailability_in_transaction(
                        &owner,
                        &work_key,
                        &TargetFailure::IoUnavailable,
                    )
                    .unwrap();
                assert!(pending
                    .transition_in_transaction(&owner, RunState::Running, RunState::Partial)
                    .is_err());
                pending
                    .transition_in_transaction(&owner, RunState::Running, RunState::Failed)
                    .unwrap();
                Ok::<_, RunRepoError>(())
            })
            .unwrap();
        let repository = StructureRunRepo::new(&connection);
        let saved = repository
            .get_checkpoint(&owner.key, &owner.attempt_id, &work_key, &receipt_id)
            .unwrap()
            .unwrap();
        assert_eq!(saved.payload["sourceComplete"], complete);
        let historical = repository
            .latest_checkpoint(&owner.key, &owner.attempt_id, &work_key)
            .unwrap()
            .unwrap();
        assert_ne!(historical.checkpoint_id, receipt_id);
        assert_eq!(historical.payload["outputReceipt"], receipt_id);
    }
}

#[test]
fn activity_unavailability_requires_its_owner_transaction_and_preserves_immutable_content() {
    let (mut connection, owner) = setup(&[]);
    let (work_key, _) =
        succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(true));
    let repository = StructureRunRepo::new(&connection);
    assert!(matches!(
        repository.record_activity_unavailability_in_transaction(
            &owner,
            &work_key,
            &TargetFailure::IoUnavailable,
        ),
        Err(RunRepoError::Invalid(
            "write requires an existing transaction"
        ))
    ));
    let before = repository.get(&owner.key).unwrap().unwrap().event_sequence;
    let rolled_back = connection.with_immediate_tx(|transaction| {
        let pending = StructureRunRepo::new(transaction);
        let foreign = RunOwner {
            owner_id: "foreign-owner".into(),
            ..owner.clone()
        };
        assert!(matches!(
            pending.record_activity_unavailability_in_transaction(
                &foreign,
                &work_key,
                &TargetFailure::IoUnavailable,
            ),
            Err(RunRepoError::LostOwner)
        ));
        pending
            .record_activity_unavailability_in_transaction(
                &owner,
                &work_key,
                &TargetFailure::IoUnavailable,
            )
            .unwrap();
        assert!(matches!(
            pending.record_activity_unavailability_in_transaction(
                &owner,
                &work_key,
                &TargetFailure::RequiredDependencyFailed,
            ),
            Err(RunRepoError::Conflict("activity availability"))
        ));
        assert_eq!(
            pending.get(&owner.key).unwrap().unwrap().event_sequence,
            before + 1
        );
        Err::<(), _>(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rolled_back,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let repository = StructureRunRepo::new(&connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().event_sequence,
        before
    );
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &work_key)
            .unwrap(),
        None
    );
}

#[test]
fn rejected_final_state_rolls_back_availability_targets_and_events_together() {
    let selected = target("independent-target");
    let (mut connection, owner) = setup(std::slice::from_ref(&selected));
    let (work_key, _) =
        succeeded_source_activity(&mut connection, &owner, "build-source-catalog", Some(true));
    let repository = StructureRunRepo::new(&connection);
    let before = repository.get(&owner.key).unwrap().unwrap();
    let rolled_back = connection.with_immediate_tx(|transaction| {
        let pending = StructureRunRepo::new(transaction);
        pending
            .record_activity_unavailability_in_transaction(
                &owner,
                &work_key,
                &TargetFailure::IoUnavailable,
            )
            .unwrap();
        pending
            .record_target_in_transaction(&owner, &result(&selected, true))
            .unwrap();
        assert!(pending
            .transition_in_transaction(&owner, RunState::Running, RunState::Succeeded)
            .is_err());
        Err::<(), _>(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rolled_back,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let repository = StructureRunRepo::new(&connection);
    assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &work_key)
            .unwrap(),
        None
    );
    assert!(repository
        .list_targets(&owner.key, &owner.attempt_id, Default::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn source_failure_is_counted_without_creating_a_target_result() {
    let selector = target("independent");
    let (connection, owner) = setup(std::slice::from_ref(&selector));
    failed_source_activity(&connection, &owner);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&selector, true))
        .unwrap();
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
    let targets = repository
        .list_targets(&owner.key, &owner.attempt_id, Default::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 1);
    assert_eq!(targets.entries[0].target_id, selector.identity().unwrap());
}

#[test]
fn a_run_with_only_a_failed_source_finishes_failed_without_target_coverage() {
    let (connection, owner) = setup(&[]);
    failed_source_activity(&connection, &owner);
    let repository = StructureRunRepo::new(&connection);
    repository
        .transition(&owner, RunState::Running, RunState::Failed)
        .unwrap();
    assert!(repository
        .list_targets(&owner.key, &owner.attempt_id, Default::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn failed_automatic_inventory_is_included_with_a_verified_explicit_target() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    failed_activity(&connection, &owner, &automatic);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, false))
        .unwrap();
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
}

#[test]
fn verified_automatic_inventory_is_included_with_a_failed_explicit_target() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, false))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, true))
        .unwrap();
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Failed)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
}

#[test]
fn verified_explicit_and_automatic_targets_complete_together() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, true))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn an_automatic_result_cannot_replace_a_missing_explicit_target_with_the_same_count() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    for (verified, next) in [(true, RunState::Succeeded), (false, RunState::Failed)] {
        let (connection, owner) = setup(std::slice::from_ref(&explicit));
        let repository = StructureRunRepo::new(&connection);
        repository
            .record_target(&owner, &result(&automatic, verified))
            .unwrap();
        assert!(matches!(
            repository.transition(&owner, RunState::Running, next),
            Err(RunRepoError::Invalid(
                "selected target has no persisted result"
            ))
        ));
    }
}

#[test]
fn partial_completion_requires_every_explicit_target() {
    let selected = [target("first"), target("second")];
    let (connection, owner) = setup(&selected);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&selected[0], true))
        .unwrap();
    repository
        .record_target(&owner, &result(&target("automatic"), false))
        .unwrap();
    assert!(matches!(
        repository.transition(&owner, RunState::Running, RunState::Partial),
        Err(RunRepoError::Invalid(
            "selected target has no persisted result"
        ))
    ));
}

#[test]
fn omitting_a_registered_automatic_target_cannot_produce_success() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    failed_activity(&connection, &owner, &automatic);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    assert!(matches!(
        repository.transition(&owner, RunState::Running, RunState::Succeeded),
        Err(RunRepoError::Invalid(
            "registered activity has no persisted result"
        ))
    ));
    repository
        .record_target(&owner, &result(&automatic, false))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
}

#[test]
fn automatic_inventory_results_can_finish_a_request_without_explicit_targets() {
    for verified in [false, true] {
        let (connection, owner) = setup(&[]);
        let repository = StructureRunRepo::new(&connection);
        repository
            .record_target(&owner, &result(&target("automatic"), verified))
            .unwrap();
        repository
            .transition(
                &owner,
                RunState::Running,
                if verified {
                    RunState::Succeeded
                } else {
                    RunState::Failed
                },
            )
            .unwrap();
    }
}

#[test]
fn rejected_completion_does_not_commit_new_results_or_events() {
    let selected = [target("first"), target("second")];
    let (mut connection, owner) = setup(&selected);
    let repository = StructureRunRepo::new(&connection);
    let before = repository.get(&owner.key).unwrap().unwrap();
    let rolled_back = connection.with_immediate_tx(|transaction| {
        let pending = StructureRunRepo::new(transaction);
        pending
            .record_target_in_transaction(&owner, &result(&selected[0], true))
            .unwrap();
        pending
            .record_target_in_transaction(&owner, &result(&target("automatic"), true))
            .unwrap();
        assert!(pending
            .transition_in_transaction(&owner, RunState::Running, RunState::Succeeded)
            .is_err());
        Err::<(), _>(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rolled_back,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let repository = StructureRunRepo::new(&connection);
    assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
    let count = target_result_count(&connection, &owner.key).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn a_previous_attempt_result_cannot_supply_a_missing_current_target() {
    let explicit = target("explicit");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        attempt_id: "retry".into(),
        owner_id: "retry-owner".into(),
        ..owner.clone()
    };
    repository
        .retry(&owner, RunState::Interrupted, &next)
        .unwrap();
    repository
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    repository
        .record_target(&next, &result(&target("automatic"), true))
        .unwrap();
    assert!(matches!(
        repository.transition(&next, RunState::Running, RunState::Succeeded),
        Err(RunRepoError::Invalid(
            "selected target has no persisted result"
        ))
    ));
}
