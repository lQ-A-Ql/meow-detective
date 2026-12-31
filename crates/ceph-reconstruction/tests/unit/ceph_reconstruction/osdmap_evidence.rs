use std::path::Path;

use super::*;

#[test]
fn native_map_matches_monitor_dump_and_rejects_modified_or_stale_bytes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/ceph-rbd-native");
    let mut bytes = std::fs::read(root.join("osdmap.bin")).unwrap();
    let expected: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("osdmap.json")).unwrap()).unwrap();
    let epoch = expected["epoch"].as_u64().unwrap() as u32;
    let map = native::decode(&bytes, epoch).unwrap();
    assert_eq!(map.ceph_fsid, expected["fsid"]);
    let osds = expected["osds"].as_array().unwrap();
    assert_eq!(map.osds_by_id.len(), osds.len());
    for device in osds {
        let id = device["osd"].as_u64().unwrap() as u32;
        assert_eq!(map.osds_by_id[&id].to_string(), device["uuid"]);
    }
    for pool in expected["pools"].as_array().unwrap() {
        let id = pool["pool"].as_i64().unwrap();
        let placement = map.pool_placement(id).unwrap();
        assert_eq!(map.pools[&id].min_size, pool["min_size"]);
        assert_eq!(map.pools[&id].crush_rule.unwrap(), pool["crush_rule"]);
        assert_eq!(placement.groups.len() as u64, pool["pg_num"]);
        assert_eq!(
            placement.replica_policy().unwrap().expected_count() as u64,
            pool["size"]
        );
        for group in placement.groups {
            assert_eq!(group.epoch, Some(u64::from(epoch)));
            assert_eq!(group.slots.len(), osds.len());
            assert_eq!(group.placement_domains.len(), group.slots.len());
        }
    }
    let mut other = native::decode(&bytes, epoch).unwrap();
    map.require_same_placement(&other).unwrap();
    other.pools.values_mut().next().unwrap().size -= 1;
    assert_eq!(
        map.require_same_placement(&other),
        Err(OsdMapEvidenceError::InconsistentMaps)
    );
    assert!(native::decode(&bytes[..bytes.len() - 1], epoch).is_err());
    assert!(native::decode(&bytes, epoch + 1).is_err());
    bytes[24] ^= 1;
    assert!(matches!(
        native::decode(&bytes, epoch),
        Err(OsdMapEvidenceError::Checksum)
    ));
}

#[test]
#[ignore = "requires a PVE BlueStore diagnostic source database"]
fn real_pve_map_is_bound_to_bluestore_membership() {
    use crate::ceph_reconstruction::RadosReplicaSource;
    use persistence_source::repositories::CephOsdRepo;

    let path = PathBuf::from(std::env::var_os("FORENSICS_PVE_OSD_FIXTURE").unwrap());
    let source_id = path
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let conn = persistence_source::SourceReadSession::open_at_path(&path).unwrap();
    let devices = CephOsdRepo::new(&conn)
        .find_by_data_source(source_id)
        .unwrap();
    let [device] = devices.as_slice() else {
        panic!("expected one OSD")
    };
    let replica = RadosReplicaSource::with_identity(
        domain::DataSourceId(source_id.to_owned()),
        &device.id,
        &path,
        ReplicaIdentity::from_inventory(device.whoami, &device.osd_uuid, device.ceph_fsid.clone()),
    )
    .unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let map = load_native(std::slice::from_ref(&replica), &cancel)
        .unwrap()
        .unwrap();
    let mut wrong = replica.identity.clone();
    wrong.osd_id = Some(1);
    assert_eq!(
        map.validate_membership([&wrong]),
        Err(OsdMapEvidenceError::ReplicaIdentityMismatch)
    );
    let placement = map.pool_placement(2).unwrap();
    assert_eq!(map.epoch, 522);
    assert_eq!(placement.groups.len(), 32);
    for group in placement.groups {
        assert_eq!(
            group.slots.into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([0, 1, 2])
        );
        assert_eq!(
            group
                .placement_domains
                .into_iter()
                .collect::<BTreeSet<_>>()
                .len(),
            3
        );
    }
}

fn validate_inventory_membership(
    case_root: &Path,
    cluster_id: &str,
    identities: &[ReplicaIdentity],
) -> Result<Option<usize>, OsdMapEvidenceError> {
    load_verified(case_root, cluster_id)?
        .map(|document| document.validate_membership(identities))
        .transpose()
}

fn placement_for(root: &Path, pool_id: i64) -> Result<PoolPlacement, OsdMapEvidenceError> {
    load_verified(root, "cluster-1")?
        .expect("written map")
        .pool_placement(pool_id)
}

#[test]
fn missing_map_has_no_policy_and_invalid_map_does_not_expose_paths() {
    let root = tempfile::TempDir::new().unwrap();
    assert!(load_verified(root.path(), "cluster-1").unwrap().is_none());
    write_document(root.path(), "invalid");
    let error = load_verified(root.path(), "cluster-1").unwrap_err();
    assert_eq!(error, OsdMapEvidenceError::Json);
    assert!(!error
        .to_string()
        .contains(root.path().to_string_lossy().as_ref()));
}

fn document(pool_count: &str, digest: &str) -> String {
    format!(
        r#"{{"schemaVersion":2,"evidenceKind":"ceph_osdmap_poolmap","clusterId":"cluster-1","cephFsid":"11111111-1111-1111-1111-111111111111","cephRevision":"reef-18.2.1","epoch":17,"pools":{pool_count},"osds":[{{"osdId":1,"osdUuid":"22222222-2222-2222-2222-222222222222","up":true,"in":true,"weight":1000000,"address":"10.0.0.1:6800","cephFsid":"11111111-1111-1111-1111-111111111111"}}],"evidenceDigest":"{digest}","source":{{"sourceKind":"offline_snapshot","sourceId":"snapshot-17"}},"osdmapPayloadDigest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","poolmapPayloadDigest":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","mapBindingDigest":"placeholder-binding","epochHistory":[{{"epoch":17,"osdmapPayloadDigest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","poolmapPayloadDigest":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","mapBindingDigest":"placeholder-binding"}}]}}"#
    )
}

fn write_document(root: &Path, payload: &str) {
    let path = evidence_path(root, "cluster-1", "osdmap-evidence.json");
    let directory = path.parent().expect("evidence directory");
    std::fs::create_dir_all(directory).expect("evidence directory");
    std::fs::write(path, payload).expect("evidence document");
}

fn with_digest(payload: String) -> String {
    let mut parsed: EvidenceDocument = serde_json::from_str(&payload).expect("fixture JSON");
    let binding = binding_digest_for(
        &parsed,
        parsed.epoch,
        &parsed.osdmap_payload_digest,
        &parsed.poolmap_payload_digest,
    );
    parsed.map_binding_digest = binding.clone();
    parsed.epoch_history[0].map_binding_digest = binding;
    parsed.evidence_digest.clear();
    parsed.evidence_digest = canonical_digest(&mut parsed).expect("canonical digest");
    serde_json::to_string(&parsed).expect("fixture serialization")
}

#[test]
fn placement_requires_complete_epoch_bound_acting_sets_and_matching_rule() {
    let root = tempfile::TempDir::new().unwrap();
    let payload = with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":2,"minSize":1,"pgNum":2,"pgpNum":2,"crushRule":7}]"#,
        "placeholder",
    ));
    let mut evidence: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let mut second = evidence["osds"][0].clone();
    second["osdId"] = 2.into();
    second["osdUuid"] = "33333333-3333-3333-3333-333333333333".into();
    evidence["osds"].as_array_mut().unwrap().push(second);
    let placement = serde_json::json!({
        "epoch": 17, "mapBindingDigest": evidence["mapBindingDigest"],
        "crushRule": 7, "failureDomain": "rack",
        "locations": {
            "1": {"host": "node-a", "rack": "rack-a"},
            "2": {"host": "node-b", "rack": "rack-a"}
        },
        "acting": {"0": [1,2], "1": [2,1]}
    });
    let mut resolve = |record| {
        evidence["pools"][0]["placement"] = record;
        write_document(root.path(), &with_digest(evidence.to_string()));
        placement_for(root.path(), 8)
    };
    let pool = resolve(placement.clone()).unwrap();
    let policy = pool.replica_policy().unwrap();
    assert_eq!(policy.expected_count(), 2);
    policy.validate_for_pool(8).unwrap();
    let groups = pool.groups;
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].placement_domains, ["rack-a", "rack-a"]);
    assert_eq!(groups[1].slots, [2, 1]);
    let mut hosts = placement.clone();
    hosts["failureDomain"] = "host".into();
    let groups = resolve(hosts).unwrap().groups;
    assert_eq!(groups[1].placement_domains, ["node-b", "node-a"]);
    for (field, value) in [
        ("epoch", 16.into()),
        ("crushRule", 8.into()),
        ("mapBindingDigest", "unrelated".into()),
        ("acting", serde_json::json!({"0":[1,2]})),
        ("acting", serde_json::json!({"0":[1,1],"1":[1,2]})),
        ("acting", serde_json::json!({"0":[1,3],"1":[1,2]})),
    ] {
        let mut invalid = placement.clone();
        invalid[field] = value;
        assert_eq!(
            resolve(invalid).unwrap_err(),
            OsdMapEvidenceError::PlacementNotProven
        );
    }
}

#[test]
fn erasure_placement_preserves_shard_order_and_cannot_authorize_a_replica_reader() {
    let root = tempfile::TempDir::new().unwrap();
    let payload = with_digest(document(
        r#"[{"poolId":8,"poolType":"erasure","size":3,"minSize":2,"pgNum":1,"pgpNum":1,"crushRule":5,
        "erasure":{"technique":"reed_sol_van","dataChunks":2,"codingChunks":1}}]"#,
        "placeholder",
    ));
    let mut evidence: serde_json::Value = serde_json::from_str(&payload).unwrap();
    for id in [2, 3] {
        let mut osd = evidence["osds"][0].clone();
        osd["osdId"] = id.into();
        osd["osdUuid"] = format!("33333333-3333-3333-3333-33333333333{id}").into();
        evidence["osds"].as_array_mut().unwrap().push(osd);
    }
    evidence["pools"][0]["placement"] = serde_json::json!({
        "epoch":17, "mapBindingDigest":evidence["mapBindingDigest"], "crushRule":5,
        "failureDomain":"host",
        "locations":{"1":{"host":"a"},"2":{"host":"b"},"3":{"host":"a"}},
        "acting":{"0":[3,2,1]}
    });
    write_document(root.path(), &with_digest(evidence.to_string()));
    let map = load_verified(root.path(), "cluster-1").unwrap().unwrap();
    let placements = map.pool_placements().unwrap();
    let group = &placements[0].groups[0];
    assert_eq!(group.slots, [3, 2, 1]);
    assert_eq!(group.required, 2);
    assert_eq!(group.placement_domains, ["a", "b", "a"]);
    assert_eq!(
        placements[0].replica_policy().unwrap_err(),
        OsdMapEvidenceError::UnsupportedPoolType
    );
    evidence["pools"][0]["erasure"]["codingChunks"] = 2.into();
    write_document(root.path(), &with_digest(evidence.to_string()));
    assert_eq!(
        load_verified(root.path(), "cluster-1").unwrap_err(),
        OsdMapEvidenceError::UnsupportedPoolType
    );
}

#[test]
fn single_pool_evidence_requires_placement_proof() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    ));
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("placement proof");
    assert_eq!(error, OsdMapEvidenceError::PlacementNotProven);
}

#[test]
fn multiple_pools_require_descriptor_binding() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = with_digest(document(
        r#"[{"poolId":7,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8},{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    ));
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 9).expect_err("unknown pool");
    assert_eq!(error, OsdMapEvidenceError::PoolNotFound);
}

#[test]
fn digest_tampering_fails_closed() {
    let root = tempfile::TempDir::new().expect("root");
    let mut parsed: EvidenceDocument = serde_json::from_str(&with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    )))
    .expect("fixture JSON");
    parsed.evidence_digest = "0".repeat(64);
    let payload = serde_json::to_string(&parsed).expect("fixture serialization");
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("tampering");
    assert_eq!(error, OsdMapEvidenceError::DigestMismatch);
}

#[test]
fn unsupported_pool_type_is_rejected() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = document(
        r#"[{"poolId":8,"poolType":"erasure","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        &"0".repeat(64),
    );
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("EC unsupported");
    assert_eq!(error, OsdMapEvidenceError::UnsupportedPoolType);
}

#[test]
fn inventory_identity_must_match_the_epoch_bound_map() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    ));
    write_document(root.path(), &payload);
    let identity = ReplicaIdentity::from_inventory(
        Some(1),
        "22222222-2222-2222-2222-222222222222",
        Some("11111111-1111-1111-1111-111111111111".to_string()),
    );
    assert_eq!(
        validate_inventory_membership(root.path(), "cluster-1", &[identity])
            .expect("matching identity"),
        Some(1)
    );
}

#[test]
fn inventory_identity_mismatch_fails_closed() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    ));
    write_document(root.path(), &payload);
    let identity = ReplicaIdentity::from_inventory(
        Some(2),
        "22222222-2222-2222-2222-222222222222",
        Some("11111111-1111-1111-1111-111111111111".to_string()),
    );
    let error = validate_inventory_membership(root.path(), "cluster-1", &[identity])
        .expect_err("unknown OSD must fail closed");
    assert_eq!(error, OsdMapEvidenceError::ReplicaNotInMap);
}

#[test]
fn legacy_schema_is_rejected_without_compatibility_fallback() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    )
    .replace("\"schemaVersion\":2", "\"schemaVersion\":1");
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("legacy schema");
    assert_eq!(error, OsdMapEvidenceError::Invalid("schema version"));
}

#[test]
fn epoch_history_must_be_strictly_increasing() {
    let root = tempfile::TempDir::new().expect("root");
    let mut parsed: EvidenceDocument = serde_json::from_str(&with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    )))
    .expect("fixture JSON");
    parsed.epoch_history.push(parsed.epoch_history[0].clone());
    parsed.evidence_digest.clear();
    parsed.evidence_digest = canonical_digest(&mut parsed).expect("canonical digest");
    let payload = serde_json::to_string(&parsed).expect("fixture serialization");
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("epoch binding");
    assert_eq!(error, OsdMapEvidenceError::Invalid("epoch monotonicity"));
}

#[test]
fn historical_epoch_binding_uses_the_historical_epoch() {
    let root = tempfile::TempDir::new().expect("root");
    let mut parsed: EvidenceDocument = serde_json::from_str(&with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    )))
    .expect("fixture JSON");
    let mut historical = parsed.epoch_history[0].clone();
    historical.epoch = 16;
    historical.osdmap_payload_digest =
        "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd".to_string();
    historical.poolmap_payload_digest =
        "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".to_string();
    historical.map_binding_digest = binding_digest_for(
        &parsed,
        historical.epoch,
        &historical.osdmap_payload_digest,
        &historical.poolmap_payload_digest,
    );
    parsed.epoch_history.insert(0, historical);
    parsed.evidence_digest.clear();
    parsed.evidence_digest = canonical_digest(&mut parsed).expect("canonical digest");
    let payload = serde_json::to_string(&parsed).expect("fixture serialization");
    write_document(root.path(), &payload);
    assert_eq!(
        validate_inventory_membership(
            root.path(),
            "cluster-1",
            &[ReplicaIdentity::from_inventory(
                Some(1),
                "22222222-2222-2222-2222-222222222222",
                Some("11111111-1111-1111-1111-111111111111".to_string()),
            )],
        )
        .expect("historical map validation"),
        Some(1)
    );
}

#[test]
fn map_binding_digest_binds_fsid_revision_and_payloads() {
    let root = tempfile::TempDir::new().expect("root");
    let mut parsed: EvidenceDocument = serde_json::from_str(&with_digest(document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    )))
    .expect("fixture JSON");
    parsed.osdmap_payload_digest =
        "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".to_string();
    parsed.evidence_digest.clear();
    parsed.evidence_digest = canonical_digest(&mut parsed).expect("canonical digest");
    let payload = serde_json::to_string(&parsed).expect("fixture serialization");
    write_document(root.path(), &payload);
    let error = placement_for(root.path(), 8).expect_err("binding mismatch");
    assert_eq!(error, OsdMapEvidenceError::Invalid("map binding digest"));
}

#[test]
fn uuid_deduplication_is_canonical_and_case_insensitive() {
    let root = tempfile::TempDir::new().expect("root");
    let payload = document(
        r#"[{"poolId":8,"poolType":"replicated","size":1,"minSize":1,"pgNum":8,"pgpNum":8}]"#,
        "placeholder",
    );
    let mut parsed: EvidenceDocument =
        serde_json::from_str(&with_digest(payload)).expect("fixture JSON");
    parsed.osds[0].osd_uuid = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_string();
    parsed.osds.push(OsdRecord {
        osd_id: 2,
        osd_uuid: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".to_string(),
        up: true,
        in_cluster: true,
        weight: 1_000_000,
        address: "10.0.0.2:6800".to_string(),
        ceph_fsid: parsed.ceph_fsid.clone(),
    });
    parsed.evidence_digest.clear();
    parsed.evidence_digest = canonical_digest(&mut parsed).expect("canonical digest");
    write_document(
        root.path(),
        &serde_json::to_string(&parsed).expect("fixture serialization"),
    );
    let error = validate_inventory_membership(
        root.path(),
        "cluster-1",
        &[ReplicaIdentity::from_inventory(
            Some(1),
            "22222222-2222-2222-2222-222222222222",
            Some("11111111-1111-1111-1111-111111111111".to_string()),
        )],
    )
    .expect_err("duplicate UUID");
    assert_eq!(error, OsdMapEvidenceError::Duplicate("OSD UUIDs"));
}

#[test]
fn oversized_evidence_is_rejected_before_json_parsing() {
    let root = tempfile::TempDir::new().expect("root");
    let path = evidence_path(root.path(), "cluster-1", "osdmap-evidence.json");
    let directory = path.parent().expect("evidence directory");
    std::fs::create_dir_all(directory).expect("evidence directory");
    std::fs::write(path, vec![b'{'; 8 * 1024 * 1024 + 1]).expect("evidence document");
    let error = validate_inventory_membership(root.path(), "cluster-1", &[])
        .expect_err("oversized evidence");
    assert_eq!(error, OsdMapEvidenceError::Invalid("evidence size"));
}

#[test]
fn typed_ceph_scope_ids_use_a_filesystem_safe_evidence_key() {
    let root = tempfile::TempDir::new().expect("root");
    let path = evidence_path(
        root.path(),
        "scope:ceph:18ea03d0-b1f3-4975-b552-12df7e0b53f1",
        "osdmap-evidence.json",
    );
    assert!(!path.to_string_lossy().contains("scope:ceph:"));
    assert!(path.starts_with(root.path()));
}
