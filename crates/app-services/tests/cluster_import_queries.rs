use app_services::analysis::get_linux_evidence_set_summary;
use app_services::cases as case_service;
use domain::{
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, DataSourceProvenanceStatus,
};
use evidence_access::datasource_service::{LvmLogicalVolumeIdentity, LvmPhysicalVolumeSource};
use evidence_access::storage_pools::{
    write_mdraid_descriptor, MdRaidArrayPlan, MdRaidMemberOrigin, MdRaidMemberPlan,
};
use fs_lvm::mdraid::MdRaidSuperblock;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LinuxImportSetMemberRecord;
use persistence_sqlite::repositories::LinuxImportSetRecord;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::StepFilters;
use serde_json::Value;
use source_reconstruction::cluster_service::{self, ClusterServiceError, LinuxImportPhaseInput};

#[test]
fn phase_ledger_preserves_results_and_retries_only_its_own_import_set_phase() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Phase Ledger", None).unwrap();
    let conn = case.write_session().unwrap();
    for (set, phase, success, expected_attempt) in [
        ("set-a", "initialize", false, 1),
        ("set-a", "initialize", true, 2),
        ("set-b", "initialize", true, 1),
        ("set-a", "finalize", true, 1),
    ] {
        let error = (!success).then_some("import-failed");
        let step = cluster_service::record_linux_import_phase(
            &*conn,
            &case.case_root,
            LinuxImportPhaseInput {
                case_id: &case.meta.id,
                import_set_id: set,
                phase,
                success,
                error,
                ready_count: 2,
                failed_count: u32::from(!success),
            },
        )
        .unwrap();
        let params: Value = serde_json::from_str(&step.params_json).unwrap();
        assert_eq!(params["attempt"], expected_attempt);
        assert_eq!(params["importSetId"], set);
        assert_eq!(params["phase"], phase);
        assert_eq!(params["readyCount"], 2);
        assert_eq!(params["failedCount"], u32::from(!success));
        assert_eq!(params["error"], serde_json::to_value(error).unwrap());
        assert_eq!(step.success, Some(success));
        assert_eq!(step.error_code.as_deref(), error);
        assert!(step.case_state_hash.is_some());
    }
    let reader = persistence_sqlite::CaseReadSession::open(&case.db_path()).unwrap();
    assert_eq!(
        persistence_sqlite::investigation_steps::list_steps(
            &reader,
            &case.meta.id.0,
            &StepFilters::default(),
        )
        .unwrap()
        .len(),
        4
    );
    persistence_sqlite::test_fixtures::corrupt_first_investigation_step(&*conn).unwrap();
    assert!(matches!(
        cluster_service::record_linux_import_phase(
            &*conn,
            &case.case_root,
            LinuxImportPhaseInput {
                case_id: &case.meta.id,
                import_set_id: "set-a",
                phase: "initialize",
                success: true,
                error: None,
                ready_count: 2,
                failed_count: 0,
            }
        ),
        Err(ClusterServiceError::Db(_))
    ));
    assert_eq!(
        persistence_sqlite::investigation_steps::list_steps(
            &reader,
            &case.meta.id.0,
            &StepFilters::default(),
        )
        .unwrap()
        .len(),
        4,
        "Query failure must not append a false first attempt"
    );
}

fn import_set(
    conn: &impl persistence_sqlite::CaseWriteAccess,
    case_id: &str,
    id: &str,
    source: &str,
) {
    LinuxImportSetRepo::new(conn)
        .insert(&LinuxImportSetRecord {
            id: id.into(),
            case_id: case_id.into(),
            name: id.into(),
            root_path: "evidence".into(),
            import_state: "importing".into(),
            member_count: 2,
            ready_count: 0,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    for (index, source) in [Some(source), None].into_iter().enumerate() {
        LinuxImportSetRepo::new(conn)
            .insert_member(&LinuxImportSetMemberRecord {
                import_set_id: id.into(),
                member_index: index as u32,
                source_path: format!("{id}/disk{index}.E01"),
                source_kind: "e01".into(),
                data_source_id: source.map(str::to_owned),
                import_state: "pending".into(),
                last_error: None,
            })
            .unwrap();
    }
}

#[test]
fn member_binding_requires_matching_case_set_index_and_source_ownership() {
    let temporary = tempfile::tempdir().unwrap();
    let first = case_service::create_case(temporary.path(), "First", None).unwrap();
    let second = case_service::create_case(temporary.path(), "Second", None).unwrap();
    let conn = first.write_session().unwrap();
    persistence_sqlite::repositories::CaseRepo::new(&*conn)
        .create(&second.meta)
        .unwrap();
    for (case, id) in [(&first.meta.id, "source-a"), (&second.meta.id, "source-b")] {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::E01,
            source_path: temporary.path().join(format!("{id}.E01")),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&*conn)
            .insert_with_storage(
                case,
                &source,
                &persistence_source::control::source_storage(id, Some("linux"), None),
            )
            .unwrap();
    }
    import_set(&*conn, &first.meta.id.0, "set-a", "source-a");
    import_set(&*conn, &second.meta.id.0, "set-b", "source-b");
    let members = LinuxImportSetRepo::new(&*conn);
    let lookup = |case: &domain::CaseId, set, index| {
        members.find_member_source_id(&case.0, set, index).unwrap()
    };
    assert_eq!(lookup(&first.meta.id, "set-a", 0), Some("source-a".into()));
    assert_eq!(lookup(&second.meta.id, "set-b", 0), Some("source-b".into()));
    assert_eq!(lookup(&second.meta.id, "set-a", 0), None);
    assert_eq!(lookup(&first.meta.id, "set-a", 1), None);
    assert_eq!(lookup(&first.meta.id, "set-a", 2), None);
    assert_eq!(lookup(&first.meta.id, "set-a' OR 1=1 --", 0), None);
    assert_eq!(lookup(&first.meta.id, "set-a", u32::MAX), None);
    persistence_sqlite::test_fixtures::replace_import_member_source(&*conn, "set-a", 0, "source-b")
        .unwrap();
    assert_eq!(
        lookup(&first.meta.id, "set-a", 0),
        None,
        "A member cannot expose a source from another case"
    );
    let empty = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    assert!(LinuxImportSetRepo::new(&empty)
        .find_member_source_id(&first.meta.id.0, "set-a", 0)
        .is_err());
}

#[test]
fn batch_summary_lists_only_derived_sources_whose_parents_belong_to_the_batch() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "MD RAID summary", None).unwrap();
    let conn = case.write_session().unwrap();
    let import_set_id = "mdraid-summary-set";
    let parent = DataSource {
        id: DataSourceId("summary-parent".into()),
        name: "Parent metadata".into(),
        kind: DataSourceKind::Raw,
        source_path: "member.raw".into(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&*conn)
        .insert_with_storage(
            &case.meta.id,
            &parent,
            &persistence_source::control::source_storage(&parent.id.0, Some("linux"), None),
        )
        .unwrap();
    let parent_revision = persistence_sqlite::repositories::SourceRevisionRepo::new(&*conn)
        .bind(
            &case.meta.id.0,
            &parent.id.0,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId(import_set_id.into()),
                0,
                None,
            ),
            true,
        )
        .unwrap();
    LinuxImportSetRepo::new(&*conn)
        .insert(&LinuxImportSetRecord {
            id: import_set_id.into(),
            case_id: case.meta.id.0.clone(),
            name: "MD RAID summary".into(),
            root_path: "evidence".into(),
            import_state: "ready".into(),
            member_count: 1,
            ready_count: 1,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    LinuxImportSetRepo::new(&*conn)
        .insert_member(&LinuxImportSetMemberRecord {
            import_set_id: import_set_id.into(),
            member_index: 0,
            source_path: "member.raw".into(),
            source_kind: "raw".into(),
            data_source_id: Some(parent.id.0.clone()),
            import_state: "ready".into(),
            last_error: None,
        })
        .unwrap();

    let plan = MdRaidArrayPlan {
        array_uuid: [7; 16],
        name: "array".into(),
        level: 0,
        layout: 1,
        chunk_sectors: 8,
        raid_disks: 1,
        min_data_size_sectors: 16,
        capacity_mismatch: false,
        source_snapshot: Default::default(),
        source_content: Vec::new(),
        members: vec![MdRaidMemberPlan {
            superblock: MdRaidSuperblock {
                metadata_version: fs_lvm::mdraid::MdRaidMetadataVersion::V1_2,
                major_version: 1,
                feature_map: 0,
                array_uuid: [7; 16],
                name: "array".into(),
                level: 0,
                layout: 1,
                size_sectors: 16,
                chunk_sectors: 8,
                raid_disks: 1,
                data_offset_sectors: 2048,
                data_size_sectors: 16,
                super_offset_sectors: 8,
                dev_number: 0,
                device_uuid: [8; 16],
                events: 10,
                recovery_offset_sectors: u64::MAX,
                resync_offset_sectors: u64::MAX,
                reshape_position_sectors: u64::MAX,
                dev_roles: vec![0],
                checksum_valid: true,
            },
            origin: MdRaidMemberOrigin::Lvm {
                vg_name: "vg".into(),
                vg_uuid: "vg-1".into(),
                lv_name: "lv".into(),
                lv_uuid: "lv-1".into(),
                identity: LvmLogicalVolumeIdentity {
                    vg_uuid: "vg-1".into(),
                    vg_name: "vg".into(),
                    lv_uuid: "lv-1".into(),
                    lv_name: "lv".into(),
                    pv_offsets: vec![0],
                    pv_sources: vec![LvmPhysicalVolumeSource {
                        source_path: "member.raw".into(),
                        source_kind: Some(DataSourceKind::Raw),
                        offset: 0,
                        pv_uuid: "pv-1".into(),
                        pv_name: None,
                    }],
                },
            },
        }],
    };
    let descriptor = write_mdraid_descriptor(temporary.path(), &plan).unwrap();
    let fingerprint = evidence_access::storage_pools::mdraid_array_fingerprint(&plan).unwrap();
    let source_id = DataSourceId(format!(
        "mdraid-07070707070707070707070707070707-{fingerprint}"
    ));
    let source = DataSource {
        id: source_id.clone(),
        name: "MD RAID array".into(),
        kind: DataSourceKind::MdRaid,
        source_path: descriptor,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance {
            provenance_status: DataSourceProvenanceStatus::Recorded,
            ..DataSourceProvenance::unknown()
        },
    };
    let mut storage = persistence_source::control::source_storage(
        &source_id.0,
        Some("linux"),
        Some("mdraid".into()),
    );
    storage.import_state = "pending".into();
    DataSourceRepo::new(&*conn)
        .insert_with_storage(&case.meta.id, &source, &storage)
        .unwrap();
    persistence_sqlite::repositories::SourceRevisionRepo::new(&*conn)
        .bind_inputs(&case.meta.id.0, &source.id.0, &[parent_revision])
        .unwrap();

    let summary =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, import_set_id)
            .unwrap();
    assert_eq!(summary.derived_sources[0].data_source_id, source_id.0);
    assert!(!persistence_source::control::source_db_path(temporary.path(), &source_id).exists());

    let sibling = format!("{import_set_id}-other");
    LinuxImportSetRepo::new(&*conn)
        .insert(&LinuxImportSetRecord {
            id: sibling.clone(),
            case_id: case.meta.id.0.clone(),
            name: sibling.clone(),
            root_path: "other".into(),
            import_state: "ready".into(),
            member_count: 1,
            ready_count: 1,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    LinuxImportSetRepo::new(&*conn)
        .insert_member(&LinuxImportSetMemberRecord {
            import_set_id: sibling.clone(),
            member_index: 0,
            source_path: "other.raw".into(),
            source_kind: "raw".into(),
            data_source_id: None,
            import_state: "ready".into(),
            last_error: None,
        })
        .unwrap();
    use persistence_sqlite::repositories::{
        LinuxTopologyEdgeRecord, LinuxTopologyEdgeRepo, LinuxTopologyScopeRecord,
        LinuxTopologyScopeRepo,
    };
    for set in [import_set_id, sibling.as_str()] {
        for (prefix, kind, suffix) in [("pve", "pve", ""), ("os", "os_instance", ":0")] {
            LinuxTopologyScopeRepo::new(&*conn)
                .insert(&LinuxTopologyScopeRecord {
                    id: format!("scope:{prefix}:{set}{suffix}"),
                    case_id: case.meta.id.0.clone(),
                    scope_kind: kind.into(),
                    name: set.into(),
                    identity_state: "candidate".into(),
                    identity_fingerprint: None,
                    status: "partial".into(),
                    evidence_completeness: "partial".into(),
                    diagnostics_json: "[]".into(),
                })
                .unwrap();
            if set == import_set_id {
                use persistence_sqlite::repositories::{
                    LinuxTopologyMembershipRecord, LinuxTopologyMembershipRepo,
                };
                LinuxTopologyMembershipRepo::new(&*conn)
                    .insert(&LinuxTopologyMembershipRecord {
                        scope_id: format!("scope:{prefix}:{set}{suffix}"),
                        data_source_id: parent.id.0.clone(),
                        role: "unknown".into(),
                        member_index: None,
                        confidence: "candidate".into(),
                        provenance_json: "{}".into(),
                    })
                    .unwrap();
            }
        }
    }
    for target in [import_set_id, sibling.as_str()] {
        LinuxTopologyEdgeRepo::new(&*conn)
            .insert(&LinuxTopologyEdgeRecord {
                source_scope_id: format!("scope:pve:{import_set_id}"),
                target_scope_id: format!("scope:os:{target}:0"),
                edge_kind: "hosts".into(),
                confidence: "candidate".into(),
                provenance_json: "{}".into(),
            })
            .unwrap();
    }
    let summary =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, import_set_id)
            .unwrap();
    assert_eq!(summary.scopes.len(), 2);
    assert_eq!(summary.edges.len(), 1);
    assert_eq!(
        summary.edges[0].target_scope_id,
        format!("scope:os:{import_set_id}:0")
    );
    assert!(summary.scopes.iter().all(|scope| scope.member_count == 1));
    assert_eq!(summary.derived_sources.len(), 1);
    let other =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, &sibling).unwrap();
    assert!(other.scopes.is_empty());
    assert!(other.edges.is_empty());
    assert!(other.derived_sources.is_empty());
    assert_eq!(other.capability_level, "metadata_only");

    let mut outside = plan.clone();
    outside.array_uuid = [9; 16];
    outside.members[0].superblock.array_uuid = outside.array_uuid;
    let MdRaidMemberOrigin::Lvm { identity, .. } = &mut outside.members[0].origin else {
        panic!("expected logical volume origin")
    };
    identity.pv_sources.push(LvmPhysicalVolumeSource {
        source_path: "other.raw".into(),
        source_kind: Some(DataSourceKind::Raw),
        offset: 0,
        pv_uuid: "pv-other".into(),
        pv_name: None,
    });
    let other_source = DataSource {
        id: DataSourceId("cross-set-array".into()),
        source_path: write_mdraid_descriptor(temporary.path(), &outside).unwrap(),
        ..source.clone()
    };
    let mut other_storage = persistence_source::control::source_storage(
        &other_source.id.0,
        Some("linux"),
        Some("mdraid".into()),
    );
    other_storage.import_state = "ready".into();
    DataSourceRepo::new(&*conn)
        .insert_with_storage(&case.meta.id, &other_source, &other_storage)
        .unwrap();
    let summary =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, import_set_id)
            .unwrap();
    assert_eq!(summary.derived_sources.len(), 1);
    assert_eq!(summary.capability_level, "metadata_only");
}

#[test]
fn summary_rejects_manifest_contents_with_an_unchanged_digest() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Manifest verification", None).unwrap();
    let root = temporary.path().join("evidence");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("member-a.raw"), [0; 512]).unwrap();
    std::fs::write(root.join("member-b.raw"), [0; 512]).unwrap();
    let mut plan = cluster_service::plan_linux_evidence_set_import(&root, None).unwrap();
    plan.skipped_entries
        .push(cluster_service::LinuxEvidenceSetSkippedEntry {
            relative_path: "unreadable-node".into(),
            reason: "read_dir:permission denied".into(),
        });
    let conn = case.write_session().unwrap();
    cluster_service::register_linux_evidence_set_import(&*conn, &case.meta.id, &plan).unwrap();
    let manifest =
        cluster_service::write_linux_evidence_set_manifest(&case.case_root, &plan).unwrap();
    let summary =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, &plan.import_set_id)
            .unwrap();
    assert!(summary.manifest_digest.is_some());
    assert!(summary
        .diagnostics
        .iter()
        .any(|value| { value.contains("unreadable-node") && value.contains("permission denied") }));
    let mut document: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    document["members"][0]["sourceSizeBytes"] = 7.into();
    std::fs::write(&manifest, serde_json::to_vec(&document).unwrap()).unwrap();
    let summary =
        get_linux_evidence_set_summary(&*conn, &case.case_root, &case.meta.id, &plan.import_set_id)
            .unwrap();
    assert!(summary.manifest_digest.is_none());
    assert!(summary
        .diagnostics
        .iter()
        .any(|value| value.contains("manifest is missing or invalid")));
}

#[test]
fn analysis_query_facade_keeps_case_ownership_and_empty_cluster_values() {
    use app_services::analysis;
    use domain::analysis_query::AnalysisParseStatusDto;
    use persistence_sqlite::CaseReadAccess;

    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/analysis-query-facade");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let first = case_service::create_case(directory.path(), "First query", None).unwrap();
    let second = case_service::create_case(directory.path(), "Second query", None).unwrap();
    let writer = first.write_session().unwrap();
    persistence_sqlite::repositories::CaseRepo::new(&*writer)
        .create(&second.meta)
        .unwrap();
    for (case_id, set) in [(&first.meta.id, "set-a"), (&second.meta.id, "set-b")] {
        LinuxImportSetRepo::new(&*writer)
            .insert(&LinuxImportSetRecord {
                id: set.into(),
                case_id: case_id.0.clone(),
                name: set.into(),
                root_path: "synthetic-evidence".into(),
                import_state: "importing".into(),
                member_count: 1,
                ready_count: 0,
                failed_count: 0,
                last_error: None,
            })
            .unwrap();
        LinuxImportSetRepo::new(&*writer)
            .insert_member(&LinuxImportSetMemberRecord {
                import_set_id: set.into(),
                member_index: 0,
                source_path: format!("synthetic-evidence/{set}/member.raw"),
                source_kind: "raw".into(),
                data_source_id: None,
                import_state: "pending".into(),
                last_error: None,
            })
            .unwrap();
    }
    let changes = writer.total_changes();
    let reader = persistence_sqlite::CaseReadSession::open(&first.db_path()).unwrap();
    let sets = analysis::list_linux_evidence_sets(&reader, &first.meta.id).unwrap();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].import_set_id, "set-a");
    let summary = analysis::get_linux_evidence_set_summary(
        &reader,
        &first.case_root,
        &first.meta.id,
        "set-a",
    )
    .unwrap();
    assert_eq!(summary.manifest_digest, None);
    assert_eq!(summary.manifest_schema_version, None);
    assert_eq!(summary.member_count, 1);
    assert_eq!(summary.ready_count, 0);
    assert_eq!(summary.members.len(), 1);
    assert_eq!(summary.members[0].member_index, 0);
    assert_eq!(summary.members[0].data_source_id, None);
    assert_eq!(summary.members[0].import_state, "pending");
    assert!(summary
        .diagnostics
        .iter()
        .any(|value| value.contains("manifest")));
    assert!(matches!(
        analysis::get_linux_evidence_events(
            &reader,
            &first.case_root,
            &first.meta.id,
            "set-a",
            u64::MAX,
            500,
        ),
        Err(ClusterServiceError::IncompleteImportSet)
    ));
    for set in ["set-b", "missing"] {
        assert!(matches!(
            analysis::get_linux_evidence_set_summary(
                &reader,
                &first.case_root,
                &first.meta.id,
                set,
            ),
            Err(ClusterServiceError::InvalidClusterId)
        ));
        assert!(matches!(
            analysis::get_linux_evidence_events(
                &reader,
                &first.case_root,
                &first.meta.id,
                set,
                0,
                0,
            ),
            Err(ClusterServiceError::InvalidClusterId)
        ));
    }
    let source = DataSourceId("unassigned-source".into());
    let kubernetes = analysis::get_source_kubernetes_cluster_summary(
        &reader,
        &first.case_root,
        &first.meta.id,
        &source,
    )
    .unwrap();
    assert!(matches!(
        kubernetes.status,
        AnalysisParseStatusDto::NotFound
    ));
    assert_eq!(kubernetes.selected_data_source_id, source.0);
    assert_eq!(kubernetes.scope_id, None);
    assert_eq!(kubernetes.scope_name, None);
    assert!(kubernetes.nodes.is_empty());
    assert!(kubernetes.artifacts.is_empty());
    assert_eq!(writer.total_changes(), changes);
}
