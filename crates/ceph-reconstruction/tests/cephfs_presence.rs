use ceph_reconstruction::ceph_reconstruction::{
    assess_cephfs_presence, CephFsFilesystemPresenceRecord, CephFsMapPresenceSnapshot,
    CephFsMdsFilesystemPresenceRecord, CephFsMdsMapPresenceSnapshot, CephFsPresenceAssessment,
    CephFsPresenceDiagnostic, CephFsPresenceEvidence, CephFsPresenceMapKind, CephFsPresenceState,
    FSMAP_PRESENCE_KEY, MDSMAP_PRESENCE_KEY,
};

const CAPTURED_AT: &str = "2026-07-19T00:00:00Z";

fn fsmap(
    source_id: &str,
    epoch: u64,
    filesystems: Vec<CephFsFilesystemPresenceRecord>,
) -> CephFsMapPresenceSnapshot {
    CephFsMapPresenceSnapshot {
        schema_version: 1,
        cluster_identity: "ceph-cluster-a".to_string(),
        source_identity: source_id.to_string(),
        inventory_identity: format!("inventory-{source_id}"),
        epoch,
        captured_at: CAPTURED_AT.to_string(),
        filesystems,
    }
}

fn mdsmap(
    source_id: &str,
    fsmap_epoch: u64,
    epoch: u64,
    filesystems: Vec<CephFsMdsFilesystemPresenceRecord>,
) -> CephFsMdsMapPresenceSnapshot {
    CephFsMdsMapPresenceSnapshot {
        schema_version: 1,
        cluster_identity: "ceph-cluster-a".to_string(),
        source_identity: source_id.to_string(),
        inventory_identity: format!("inventory-{source_id}"),
        fsmap_epoch,
        epoch,
        captured_at: CAPTURED_AT.to_string(),
        filesystems,
    }
}

fn evidence(
    source_id: &str,
    fsmap: CephFsMapPresenceSnapshot,
    mdsmap: CephFsMdsMapPresenceSnapshot,
) -> CephFsPresenceEvidence {
    CephFsPresenceEvidence::new(source_id, Some(fsmap), Some(mdsmap))
}

fn valid_filesystem() -> CephFsFilesystemPresenceRecord {
    filesystem_with_id(1)
}

fn filesystem_with_id(filesystem_id: u64) -> CephFsFilesystemPresenceRecord {
    CephFsFilesystemPresenceRecord {
        filesystem_id,
        metadata_pool_id: 10,
        data_pool_ids: vec![11],
    }
}

fn valid_mds_filesystem() -> CephFsMdsFilesystemPresenceRecord {
    mds_filesystem_with_id(1)
}

fn mds_filesystem_with_id(filesystem_id: u64) -> CephFsMdsFilesystemPresenceRecord {
    CephFsMdsFilesystemPresenceRecord {
        filesystem_id,
        rank_count: 0,
    }
}

#[test]
fn complete_empty_maps_prove_cephfs_absent() {
    let assessment = assess_cephfs_presence(
        &[
            evidence(
                "source-a",
                fsmap("source-a", 7, Vec::new()),
                mdsmap("source-a", 7, 9, Vec::new()),
            ),
            evidence(
                "source-b",
                fsmap("source-b", 7, Vec::new()),
                mdsmap("source-b", 7, 9, Vec::new()),
            ),
        ],
        2,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Absent);
    assert_eq!(assessment.filesystem_count, 0);
    assert_eq!(
        assessment.cluster_identity.as_deref(),
        Some("ceph-cluster-a")
    );
    assert_eq!(assessment.source_ids, ["source-a", "source-b"]);
    assert!(assessment.filesystems.is_empty());
    assert!(assessment.diagnostics.is_empty());
}

#[test]
fn complete_non_empty_maps_prove_cephfs_present_even_without_active_mds() {
    let assessment = assess_cephfs_presence(
        &[
            evidence(
                "source-a",
                fsmap("source-a", 7, vec![valid_filesystem()]),
                mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
            ),
            evidence(
                "source-b",
                fsmap("source-b", 7, vec![valid_filesystem()]),
                mdsmap("source-b", 7, 9, vec![valid_mds_filesystem()]),
            ),
        ],
        2,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Present);
    assert_eq!(assessment.filesystem_count, 1);
    assert_eq!(
        assessment.cluster_identity.as_deref(),
        Some("ceph-cluster-a")
    );
    assert_eq!(assessment.filesystems, vec![valid_filesystem()]);
    assert_eq!(assessment.fsmap_epoch, Some(7));
    assert_eq!(assessment.mdsmap_epoch, Some(9));
}

#[test]
fn duplicate_or_overlapping_pool_bindings_are_indeterminate() {
    let mut filesystem = valid_filesystem();
    filesystem.data_pool_ids = vec![11, 11, 10];
    let assessment = assess_cephfs_presence(
        &[evidence(
            "source-a",
            fsmap("source-a", 7, vec![filesystem]),
            mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
        )],
        1,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::InvalidFilesystemBinding {
                filesystem_id: 1,
                ..
            }
        )
    }));
}

#[test]
fn missing_snapshot_is_indeterminate() {
    let assessment =
        assess_cephfs_presence(&[CephFsPresenceEvidence::new("source-a", None, None)], 1);

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(diagnostic, CephFsPresenceDiagnostic::MissingSnapshot { .. })
    }));
}

#[test]
fn freshness_failure_is_indeterminate() {
    let mut invalid_fsmap = fsmap("source-a", 7, vec![valid_filesystem()]);
    invalid_fsmap.captured_at = "not-a-timestamp".to_string();
    let assessment = assess_cephfs_presence(
        &[evidence(
            "source-a",
            invalid_fsmap,
            mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
        )],
        1,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::FreshnessUnproven { .. }
        )
    }));
}

#[test]
fn incomplete_source_set_is_indeterminate() {
    let assessment = assess_cephfs_presence(
        &[
            evidence(
                "source-a",
                fsmap("source-a", 7, vec![valid_filesystem()]),
                mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
            ),
            evidence(
                "source-b",
                fsmap("source-b", 7, vec![valid_filesystem()]),
                mdsmap("source-b", 7, 9, vec![valid_mds_filesystem()]),
            ),
        ],
        3,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::SourceSetIncomplete { .. }
        )
    }));
}

#[test]
fn duplicate_source_evidence_is_indeterminate() {
    let source = evidence(
        "source-a",
        fsmap("source-a", 7, vec![valid_filesystem()]),
        mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
    );
    let assessment = assess_cephfs_presence(&[source.clone(), source], 2);

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::SourceSetIncomplete {
                expected: 2,
                observed: 1,
            }
        )
    }));
}

#[test]
fn conflicting_closed_source_set_is_indeterminate() {
    let mut conflicting = fsmap("source-b", 8, vec![valid_filesystem()]);
    conflicting.cluster_identity = "other-cluster".to_string();
    let assessment = assess_cephfs_presence(
        &[
            evidence(
                "source-a",
                fsmap("source-a", 7, vec![valid_filesystem()]),
                mdsmap("source-a", 7, 9, vec![valid_mds_filesystem()]),
            ),
            evidence(
                "source-b",
                conflicting,
                mdsmap("source-b", 8, 10, vec![valid_mds_filesystem()]),
            ),
        ],
        2,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::ConflictingClusterIdentity { .. }
                | CephFsPresenceDiagnostic::ConflictingMapEpoch { .. }
        )
    }));
}

#[test]
fn conflicting_closed_source_filesystem_sets_are_indeterminate() {
    let assessment = assess_cephfs_presence(
        &[
            evidence(
                "source-a",
                fsmap(
                    "source-a",
                    7,
                    vec![filesystem_with_id(2), filesystem_with_id(1)],
                ),
                mdsmap(
                    "source-a",
                    7,
                    9,
                    vec![mds_filesystem_with_id(2), mds_filesystem_with_id(1)],
                ),
            ),
            evidence(
                "source-b",
                fsmap(
                    "source-b",
                    7,
                    vec![filesystem_with_id(3), filesystem_with_id(1)],
                ),
                mdsmap(
                    "source-b",
                    7,
                    9,
                    vec![mds_filesystem_with_id(3), mds_filesystem_with_id(1)],
                ),
            ),
        ],
        2,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    for map in [CephFsPresenceMapKind::Fsmap, CephFsPresenceMapKind::Mdsmap] {
        assert!(assessment.diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic,
                CephFsPresenceDiagnostic::ConflictingFilesystemSet {
                    source_id,
                    map: diagnostic_map,
                    expected,
                    observed,
                } if source_id == "source-b"
                    && *diagnostic_map == map
                    && expected == &vec![1, 2]
                    && observed == &vec![1, 3]
            )
        }));
    }
}

#[test]
fn missing_mds_binding_is_indeterminate() {
    let assessment = assess_cephfs_presence(
        &[evidence(
            "source-a",
            fsmap("source-a", 7, vec![valid_filesystem()]),
            mdsmap("source-a", 7, 9, Vec::new()),
        )],
        1,
    );

    assert_eq!(assessment.state, CephFsPresenceState::Indeterminate);
    assert!(assessment.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic,
            CephFsPresenceDiagnostic::MissingMdsBinding { filesystem_id: 1 }
        )
    }));
}

#[test]
fn presence_snapshot_keys_are_stable_contract_values() {
    assert_eq!(FSMAP_PRESENCE_KEY, "ceph.fsmap.presence.v1");
    assert_eq!(MDSMAP_PRESENCE_KEY, "ceph.mdsmap.presence.v1");
}

#[test]
fn presence_assessment_serializes_and_round_trips() {
    let assessment = assess_cephfs_presence(
        &[evidence(
            "source-a",
            fsmap("source-a", 7, Vec::new()),
            mdsmap("source-a", 7, 9, Vec::new()),
        )],
        1,
    );
    let encoded = serde_json::to_string(&assessment).expect("serialize assessment");
    let decoded: CephFsPresenceAssessment =
        serde_json::from_str(&encoded).expect("deserialize assessment");

    assert_eq!(decoded, assessment);
}
