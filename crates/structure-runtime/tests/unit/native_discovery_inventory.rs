use super::*;
use domain::structure::{
    AcquisitionId, NativeObservation, SourceCaptureRef, SourceRevisionContent,
};
use persistence_sqlite::test_fixtures::{insert_case, insert_source};
use serde_json::json;

#[test]
fn two_pvs_on_one_disk_keep_their_ranges_and_share_one_failure_domain() {
    let mut db = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    insert_case(&db, "case", "Inventory").unwrap();
    insert_source(&db, "case", "disk", "Disk", "raw", "disk.raw").unwrap();
    let acquisition = AcquisitionId("acquisition".into());
    let source = SourceRevisionRepo::new(&db)
        .bind(
            "case",
            "disk",
            &SourceRevisionContent::observed(acquisition.clone(), 24576, None),
            true,
        )
        .unwrap();
    let committed = |uuid: &str, start| NativeObservation {
        native_identity: format!("lvm-vg:vg-1:pv:{uuid}"),
        version: NativeVersion::LvmCommitted {
            vg_uuid: "vg-1".into(),
            seqno: 9,
        },
        location: ObservationLocation::Unavailable {
            reason: "copy extent unavailable".into(),
        },
        parser_version: "fs-lvm/committed-metadata-v4".into(),
        native_checksum_verified: true,
        details: json!({"pvUuid": uuid, "pvRange": ByteRange::new(start, 8192).unwrap()}),
    };
    let mut result = NativeObservationResult {
        kind: NativeObservationKind::Probe,
        capture: SourceCaptureRef::new(source, acquisition).unwrap(),
        inputs: vec![],
        probe: json!({"btrfsDevices":[]}),
        observations: vec![committed("pv-a", 4096), committed("pv-b", 12288)],
        plans: vec![],
    };
    let rows = db
        .with_immediate_tx(|tx| observations(tx, &result))
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|(kind, vg, _)| *kind == "volume_group" && vg == "vg1"));
    let mut inventory = StorageInventory {
        kind: "volume_group".into(),
        native_id: "vg1".into(),
        members: rows.into_iter().map(|(_, _, member)| member).collect(),
        protection: vec![],
        missing_devices: Default::default(),
    };
    assert_eq!(inventory.members[0].device_id, "pv-a");
    assert_eq!(inventory.members[1].device_id, "pv-b");
    assert_eq!(
        inventory.members[0].range,
        Some(ByteRange::new(4096, 8192).unwrap())
    );
    assert_eq!(
        inventory.members[1].range,
        Some(ByteRange::new(12288, 8192).unwrap())
    );
    assert_eq!(inventory.state(), "candidate");
    assert_eq!(
        inventory.assess_domains().shared_roots,
        ["disk".into()].into()
    );
    inventory.members[1].device_id = "pv-a".into();
    assert_eq!(inventory.state(), "conflict");
    result.observations[0].details["pvUuid"] = serde_json::Value::Null;
    assert!(db
        .with_immediate_tx(|tx| observations(tx, &result))
        .is_err());
}
