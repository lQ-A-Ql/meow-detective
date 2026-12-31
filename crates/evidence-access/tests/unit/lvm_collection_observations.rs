use super::*;
use crate::datasource_service::LvmPhysicalVolumeSource;
use domain::structure::{ByteRange, ObservationIndex, SourceRevisionRef};

#[test]
fn committed_copies_on_one_source_have_distinct_pv_observation_ids() {
    let source = LvmDiscoverySource::new("disk", domain::DataSourceKind::Raw);
    let group = fs_lvm::VolumeGroup {
        id: "volume-group".into(),
        name: "vg".into(),
        extent_size: 8192,
        seqno: 9,
        physical_volumes: vec![],
        logical_volumes: vec![],
    };
    let pvs = [("a".repeat(32), 4096), ("b".repeat(32), 12288)].map(|(uuid, offset)| {
        LvmPvDiscoveryInfo {
            source: LvmPhysicalVolumeSource {
                source_path: "disk".into(),
                source_kind: Some(domain::DataSourceKind::Raw),
                offset,
                pv_uuid: uuid.clone(),
                pv_name: None,
            },
            label: fs_lvm::LvmLabel {
                pv_uuid: uuid,
                pv_size: 8192,
                data_areas: vec![],
                metadata_areas: vec![],
            },
            range: Some(ByteRange::new(offset, 8192).unwrap()),
            volume_group: Some(group.clone()),
        }
    });
    let observations = collect(&[source], &pvs, &[]).unwrap();
    let committed = observations[0]
        .iter()
        .filter(|fact| matches!(fact.version, NativeVersion::LvmCommitted { .. }))
        .collect::<Vec<_>>();
    assert_eq!(committed.len(), 2);
    let mut ids = Vec::new();
    for (fact, pv) in committed.into_iter().zip(pvs) {
        assert_eq!(fact.details["pvUuid"], pv.label.pv_uuid);
        assert_eq!(fact.details["pvRange"], serde_json::json!(pv.range));
        assert!(matches!(
            fact.location,
            ObservationLocation::Unavailable { .. }
        ));
        let index = ObservationIndex::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "disk".into(),
                revision: 1,
            },
            fact,
            blake3::hash(&serde_json::to_vec(&fact.details).unwrap()).to_string(),
            "attempt".into(),
            "generation".into(),
            "a".repeat(64),
        )
        .unwrap();
        ids.push(index.id);
    }
    assert_ne!(ids[0], ids[1]);
}
