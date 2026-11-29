use super::*;
use crate::metadata::{
    LvMeta, PvMeta, SegmentArea, SegmentDependencies, SegmentMeta, SegmentType, VolumeGroup,
};
use crate::read_plan::{
    plan_mapped_volume_read_with_limits, NativeLvReadPlan, NativeLvReadPlanLimits,
    NativeLvReadSpan, NativeLvReadTarget,
};

fn physical(span: &NativeLvReadSpan) -> (u64, u64, usize, u64) {
    let NativeLvReadTarget::PhysicalVolume {
        pv_index,
        source_range,
        ..
    } = &span.target
    else {
        panic!("linear and striped plans must identify physical bytes");
    };
    assert_eq!(source_range.length, span.logical_range.length);
    (
        span.logical_range.start,
        span.logical_range.length,
        *pv_index,
        source_range.start,
    )
}

fn plan(
    vg: &VolumeGroup,
    lv: &LvMeta,
    offsets: &[(String, u64)],
    requested: NativeLvRange,
) -> std::result::Result<NativeLvReadPlan, NativeLvReadPlanError> {
    plan_mapped_volume_read_with_limits(
        vg,
        lv,
        offsets,
        requested,
        NativeLvReadPlanLimits::STANDARD,
    )
}

fn pv_area(name: &str, start_extent: u64) -> SegmentArea {
    SegmentArea::PhysicalVolume {
        name: name.to_string(),
        start_extent,
    }
}

fn make_test_vg() -> VolumeGroup {
    VolumeGroup {
        name: "test_vg".into(),
        id: "vg-id".into(),
        extent_size: 8192,
        seqno: 1,
        physical_volumes: vec![PvMeta {
            name: "pv0".into(),
            uuid: "pv-uuid".into(),
            pe_start: 2048,
            pe_count: 2560,
        }],
        logical_volumes: Vec::new(),
    }
}

fn linear_lv(name: &str, extent_count: u64, start_extent: u64) -> LvMeta {
    LvMeta {
        name: name.into(),
        uuid: format!("{name}-uuid"),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count,
            seg_type: SegmentType::Linear,
            stripes: vec![("pv0".into(), start_extent)],
            areas: vec![pv_area("pv0", start_extent)],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: extent_count * 8192 * 512,
    }
}

#[test]
fn linear_single_pv_mapping() {
    let vg = make_test_vg();
    let lv = linear_lv("root", 10, 0);
    let requested = NativeLvRange::new(123, 777).unwrap();
    let plan = plan(&vg, &lv, &[("pv0".into(), 2048 * 512)], requested).unwrap();
    assert_eq!(plan.requested, requested);
    assert_eq!(plan.spans.len(), 1);
    assert_eq!(physical(&plan.spans[0]), (123, 777, 0, 2048 * 512 + 123));
    assert_eq!(plan.spans[0].lv_path[0].range, requested);
}

#[test]
fn linear_with_offset() {
    let vg = make_test_vg();
    let lv = linear_lv("home", 5, 1280);
    let requested = NativeLvRange::new(2047, 1025).unwrap();
    let plan = plan(&vg, &lv, &[("pv0".into(), 2048 * 512)], requested).unwrap();
    assert_eq!(plan.spans.len(), 1);
    assert_eq!(
        physical(&plan.spans[0]),
        (2047, 1025, 0, 2048 * 512 + 1280 * 8192 * 512 + 2047)
    );
}

#[test]
fn unsupported_segment_type() {
    let vg = make_test_vg();
    let lv = LvMeta {
        name: "cache".into(),
        uuid: "lv-uuid3".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 10,
            seg_type: SegmentType::Unsupported {
                type_name: "thin-pool".into(),
            },
            stripes: vec![],
            areas: vec![],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 10 * 8192 * 512,
    };
    let error = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeLvReadPlanError::Unsupported { feature, .. } if feature.contains("thin-pool")
    ));
}

#[test]
fn striped_two_pv_mapping() {
    let vg = two_pv_vg("test_vg", 8192);
    let lv = LvMeta {
        name: "striped_lv".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 4,
            seg_type: SegmentType::Striped {
                stripe_count: 2,
                stripe_size: 8192,
            },
            stripes: vec![("pv0".into(), 0), ("pv1".into(), 0)],
            areas: vec![pv_area("pv0", 0), pv_area("pv1", 0)],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 4 * 8192 * 512,
    };
    let requested = NativeLvRange::new(8192 * 512 - 73, 2 * 8192 * 512 + 257).unwrap();
    let plan = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512), ("pv1".into(), 2048 * 512)],
        requested,
    )
    .unwrap();
    assert_eq!(
        plan.spans.iter().map(physical).collect::<Vec<_>>(),
        vec![
            (8192 * 512 - 73, 73, 0, 2048 * 512 + 8192 * 512 - 73),
            (8192 * 512, 8192 * 512, 1, 2048 * 512),
            (2 * 8192 * 512, 8192 * 512, 0, 2048 * 512 + 8192 * 512),
            (3 * 8192 * 512, 184, 1, 2048 * 512 + 8192 * 512),
        ]
    );
}

#[test]
fn striped_mapping_uses_stripe_size_chunks() {
    let vg = two_pv_vg("chunk_vg", 8);
    let lv = LvMeta {
        name: "striped_lv".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 2,
            seg_type: SegmentType::Striped {
                stripe_count: 2,
                stripe_size: 2,
            },
            stripes: vec![("pv0".into(), 0), ("pv1".into(), 10)],
            areas: vec![pv_area("pv0", 0), pv_area("pv1", 10)],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 2 * 8 * 512,
    };
    let plan = plan(
        &vg,
        &lv,
        &[("pv0".into(), 0), ("pv1".into(), 1_000_000)],
        NativeLvRange::new(511, 3074).unwrap(),
    )
    .unwrap();
    assert_eq!(
        plan.spans.iter().map(physical).collect::<Vec<_>>(),
        vec![
            (511, 513, 0, 511),
            (1024, 1024, 1, 1_000_000 + 10 * 4096),
            (2048, 1024, 0, 1024),
            (3072, 513, 1, 1_000_000 + 10 * 4096 + 1024),
        ]
    );
}

#[test]
fn multi_segment_linear() {
    let vg = make_test_vg();
    let lv = LvMeta {
        name: "multi_seg".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![
            SegmentMeta {
                start_extent: 0,
                extent_count: 5,
                seg_type: SegmentType::Linear,
                stripes: vec![("pv0".into(), 0)],
                areas: vec![pv_area("pv0", 0)],
                dependencies: SegmentDependencies::default(),
            },
            SegmentMeta {
                start_extent: 5,
                extent_count: 3,
                seg_type: SegmentType::Linear,
                stripes: vec![("pv0".into(), 128)],
                areas: vec![pv_area("pv0", 128)],
                dependencies: SegmentDependencies::default(),
            },
        ],
        size_bytes: 8 * 8192 * 512,
    };
    let boundary = 5 * 8192 * 512;
    let plan = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512)],
        NativeLvRange::new(boundary - 73, 257).unwrap(),
    )
    .unwrap();
    assert_eq!(
        plan.spans.iter().map(physical).collect::<Vec<_>>(),
        vec![
            (boundary - 73, 73, 0, 2048 * 512 + boundary - 73),
            (boundary, 184, 0, 2048 * 512 + 128 * 8192 * 512),
        ]
    );
}

#[test]
fn unsupported_gap_segment_does_not_build_partial_map() {
    let vg = make_test_vg();
    let lv = unsupported_lv("gapped", "gap in segment layout");
    let error = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(error, NativeLvReadPlanError::Unsupported { .. }));
}

#[test]
fn raid0_fails_closed_instead_of_mapping_as_striped() {
    let vg = make_test_vg();
    let lv = LvMeta {
        name: "raid0_lv".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 2,
            seg_type: SegmentType::Raid0 {
                stripe_count: 2,
                stripe_size: 8192,
            },
            stripes: vec![("pv0".into(), 0), ("pv0".into(), 100)],
            areas: vec![pv_area("pv0", 0), pv_area("pv0", 100)],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 2 * 8192 * 512,
    };
    let error = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeLvReadPlanError::Unsupported { feature, .. } if feature.contains("raid0")
    ));
}

#[test]
fn raid1_fails_closed_until_component_lv_graph_is_supported() {
    let vg = two_pv_vg("mirror_vg", 4096);
    let lv = LvMeta {
        name: "mirrored_lv".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 10,
            seg_type: SegmentType::Raid1 { mirror_count: 2 },
            stripes: vec![("pv0".into(), 0), ("pv1".into(), 0)],
            areas: vec![pv_area("pv0", 0), pv_area("pv1", 0)],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 10 * 4096 * 512,
    };
    let error = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512), ("pv1".into(), 4096 * 512)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeLvReadPlanError::Unsupported { feature, .. }
            if feature.contains("component LV graph")
    ));
}

#[test]
fn component_lv_chain_reports_unsupported_dependency_path() {
    let component = LvMeta {
        name: "cache_component".into(),
        uuid: "component-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::CacheVolume,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 1,
            seg_type: SegmentType::CacheVolume,
            stripes: Vec::new(),
            areas: vec![
                SegmentArea::LogicalVolume {
                    name: "cache_pool".into(),
                    start_extent: 0,
                },
                SegmentArea::LogicalVolume {
                    name: "origin".into(),
                    start_extent: 0,
                },
            ],
            dependencies: SegmentDependencies {
                cache_pool: Some("cache_pool".into()),
                origin: Some("origin".into()),
                ..SegmentDependencies::default()
            },
        }],
        size_bytes: 8192 * 512,
    };
    let lv = LvMeta {
        name: "component_backed".into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 1,
            seg_type: SegmentType::Linear,
            stripes: Vec::new(),
            areas: vec![SegmentArea::LogicalVolume {
                name: "cache_component".into(),
                start_extent: 0,
            }],
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 8192 * 512,
    };
    let mut vg = make_test_vg();
    vg.logical_volumes = vec![component, lv.clone()];
    let error = plan(
        &vg,
        &lv,
        &[("pv0".into(), 2048 * 512)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeLvReadPlanError::Unsupported { lv_uuid, feature }
            if lv_uuid == "lv-uuid"
                && feature.contains("cache")
                && feature.contains("component_backed -> cache_component")
    ));
}

#[test]
fn nested_logical_volume_mapping_is_bounded() {
    let depth = super::MAX_LOGICAL_VOLUME_MAPPING_DEPTH + 2;
    let mut vg = make_test_vg();
    let mut volumes = Vec::with_capacity(depth);
    for index in 0..depth {
        let name = format!("lv{index}");
        let area = if index + 1 < depth {
            SegmentArea::LogicalVolume {
                name: format!("lv{}", index + 1),
                start_extent: 0,
            }
        } else {
            pv_area("pv0", 0)
        };
        volumes.push(LvMeta {
            name,
            uuid: format!("lv-{index}-uuid"),
            status: Vec::new(),
            role: crate::metadata::LvRole::Public,
            segments: vec![SegmentMeta {
                start_extent: 0,
                extent_count: 1,
                seg_type: SegmentType::Linear,
                stripes: Vec::new(),
                areas: vec![area],
                dependencies: SegmentDependencies::default(),
            }],
            size_bytes: 8192 * 512,
        });
    }
    let root = volumes[0].clone();
    vg.logical_volumes = volumes;

    let error = plan(
        &vg,
        &root,
        &[("pv0".into(), 0)],
        NativeLvRange::new(0, 512).unwrap(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeLvReadPlanError::Native(LvmError::MetadataParseError { message, .. })
            if message.contains("logical-volume dependency chain exceeds maximum depth")
    ));
}

fn two_pv_vg(name: &str, extent_size: u64) -> VolumeGroup {
    VolumeGroup {
        name: name.into(),
        id: "vg-id".into(),
        extent_size,
        seqno: 1,
        physical_volumes: vec![
            PvMeta {
                name: "pv0".into(),
                uuid: "pv0-uuid".into(),
                pe_start: 2048,
                pe_count: 2560,
            },
            PvMeta {
                name: "pv1".into(),
                uuid: "pv1-uuid".into(),
                pe_start: 2048,
                pe_count: 2560,
            },
        ],
        logical_volumes: Vec::new(),
    }
}

fn unsupported_lv(name: &str, reason: &str) -> LvMeta {
    LvMeta {
        name: name.into(),
        uuid: "lv-uuid".into(),
        status: Vec::new(),
        role: crate::metadata::LvRole::Public,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: 7,
            seg_type: SegmentType::Unsupported {
                type_name: reason.into(),
            },
            stripes: Vec::new(),
            areas: Vec::new(),
            dependencies: SegmentDependencies::default(),
        }],
        size_bytes: 7 * 8192 * 512,
    }
}
