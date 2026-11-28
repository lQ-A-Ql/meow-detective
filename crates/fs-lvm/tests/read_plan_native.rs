use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use evidence_core::{EvidenceReader, RawImageReader};
use fs_lvm::{
    metadata::{LvRole, SegmentDependencies},
    read_plan::{
        plan_mapped_volume_read, plan_mapped_volume_read_with_limits, NativeLvRange,
        NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits, NativeLvReadTarget,
    },
    segment::validate_direct_metadata,
    LvMeta, LvmError, LvmPool, PvMeta, SegmentArea, SegmentMeta, SegmentType, VolumeGroup,
};
use sha2::{Digest, Sha256};

#[test]
fn native_cross_pv_plan_preserves_both_sources_and_matches_the_kernel_byte_oracle() {
    let root = workspace();
    let paths = (0..2)
        .map(|index| fixture(&format!("shared-ext4/pv-{index}"), root.path()))
        .collect::<Vec<_>>();
    let pool = open_pool(&paths);
    let index = pool
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "logical")
        .unwrap();
    let requested = NativeLvRange::new(0, 80 * 1024 * 1024).unwrap();
    let plan = pool.plan_volume_read(index, requested).unwrap();
    let saved = pool
        .metadata_plan()
        .plan_volume_read(index, requested)
        .unwrap();
    assert_eq!(plan, saved);
    let limits = NativeLvReadPlanLimits {
        max_visits: 64,
        max_spans: 2,
    };
    assert_eq!(
        pool.plan_volume_read_with_limits(index, requested, limits)
            .unwrap(),
        plan
    );
    assert_eq!(
        pool.metadata_plan()
            .plan_volume_read_with_limits(index, requested, limits)
            .unwrap(),
        plan
    );
    assert_eq!(plan.spans.len(), 2);
    assert_eq!(
        plan.spans[0].logical_range,
        NativeLvRange::new(0, 63 * 1024 * 1024).unwrap()
    );
    assert_eq!(
        plan.spans[1].logical_range,
        NativeLvRange::new(63 * 1024 * 1024, 17 * 1024 * 1024).unwrap()
    );
    let pv_files = pv_order(&pool, &paths);
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    for span in &plan.spans {
        let NativeLvReadTarget::PhysicalVolume {
            pv_index,
            pv_uuid,
            source_range,
        } = &span.target
        else {
            panic!("linear native LV cannot synthesize zero ranges");
        };
        assert_eq!(
            pv_uuid,
            &pool.volume_group().physical_volumes[*pv_index].uuid
        );
        let mut reader = File::open(&pv_files[*pv_index]).unwrap();
        reader.seek(SeekFrom::Start(source_range.start)).unwrap();
        let mut remaining = source_range.length;
        while remaining != 0 {
            let count = remaining.min(buffer.len() as u64) as usize;
            reader.read_exact(&mut buffer[..count]).unwrap();
            digest.update(&buffer[..count]);
            remaining -= count as u64;
        }
    }
    assert_eq!(
        hex::encode(digest.finalize()),
        "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586"
    );
    assert_eq!(
        plan.spans
            .iter()
            .map(|span| match &span.target {
                NativeLvReadTarget::PhysicalVolume { pv_uuid, .. } => pv_uuid.clone(),
                _ => unreachable!(),
            })
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
}

#[test]
fn native_partial_range_crossing_pvs_matches_independent_kernel_boundary_files() {
    let root = workspace();
    let paths = (0..2)
        .map(|index| fixture(&format!("mdraid-cross-pv-ext4/pv-{index}"), root.path()))
        .collect::<Vec<_>>();
    let pool = open_pool(&paths);
    let range = NativeLvRange::new(8 * 1024 * 1024 - 8193, 16386).unwrap();
    let ordered = pv_order(&pool, &paths);
    for member in 0..2 {
        let index = pool
            .list_volumes()
            .iter()
            .position(|volume| volume.name == format!("member{member}"))
            .unwrap();
        let plan = pool.plan_volume_read(index, range).unwrap();
        assert_eq!(plan.requested, range);
        assert_eq!(plan.spans.len(), 2);
        assert_eq!(
            plan.spans[0].logical_range,
            NativeLvRange::new(range.start, 8193).unwrap()
        );
        assert_eq!(
            plan.spans[1].logical_range,
            NativeLvRange::new(8 * 1024 * 1024, 8193).unwrap()
        );
        let expected = std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../testdata/fixtures/public-small/lvm-native/mdraid-cross-pv-ext4/member-{member}.boundary.bin"
            )),
        )
        .unwrap();
        assert_eq!(expected.len(), range.length as usize);
        assert_eq!(execute_plan(&plan, &ordered), expected);
    }
}

#[test]
fn native_embedded_pvs_preserve_absolute_coordinates_in_a_shared_source() {
    let root = workspace();
    let paths = (0..2)
        .map(|index| fixture(&format!("mdraid-cross-pv-ext4/pv-{index}"), root.path()))
        .collect::<Vec<_>>();
    let source = root.path().join("embedded-pvs.raw");
    let starts = [1024 * 1024, 67 * 1024 * 1024];
    {
        let mut output = File::create(&source).unwrap();
        for (path, start) in paths.iter().zip(starts) {
            output.seek(SeekFrom::Start(start)).unwrap();
            std::io::copy(&mut File::open(path).unwrap(), &mut output).unwrap();
        }
    }
    let embedded =
        LvmPool::discover(readers(&[source.clone(), source.clone()]), starts.to_vec()).unwrap();
    let index = embedded
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "member0")
        .unwrap();
    let range = NativeLvRange::new(8 * 1024 * 1024 - 8193, 16386).unwrap();
    let plan = embedded.plan_volume_read(index, range).unwrap();
    assert_eq!(plan.spans.len(), 2);
    let mut actual = Vec::new();
    for (span, (source_index, logical_start, physical_start)) in plan.spans.iter().zip([
        (0, range.start, starts[0] + 1024 * 1024 + range.start),
        (1, 8 * 1024 * 1024, starts[1] + 1024 * 1024),
    ]) {
        assert_eq!(
            span.logical_range,
            NativeLvRange::new(logical_start, 8193).unwrap()
        );
        assert_eq!(span.lv_path[0].range, span.logical_range);
        let NativeLvReadTarget::PhysicalVolume {
            pv_index,
            pv_uuid,
            source_range,
        } = &span.target
        else {
            panic!("native embedded PV must retain its physical source");
        };
        let mut original = File::open(&paths[source_index]).unwrap();
        let label = fs_lvm::label::parse_pv_label(&mut original, 0).unwrap();
        assert_eq!(pv_uuid.replace('-', ""), label.pv_uuid.replace('-', ""));
        assert_eq!(
            pv_uuid,
            &embedded.volume_group().physical_volumes[*pv_index].uuid
        );
        assert_eq!(
            *source_range,
            NativeLvRange::new(physical_start, 8193).unwrap()
        );
        let mut file = File::open(&source).unwrap();
        file.seek(SeekFrom::Start(source_range.start)).unwrap();
        let mut bytes = vec![0; source_range.length as usize];
        file.read_exact(&mut bytes).unwrap();
        actual.extend(bytes);
    }
    assert_eq!(
        actual,
        std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
                "../../testdata/fixtures/public-small/lvm-native/mdraid-cross-pv-ext4/member-0.boundary.bin",
            ),
        )
        .unwrap()
    );
}

#[test]
fn native_plan_reopen_retains_identity_and_rejects_ranges_beyond_the_lv() {
    let root = workspace();
    let paths = (0..2)
        .map(|index| fixture(&format!("shared-ext4/pv-{index}"), root.path()))
        .collect::<Vec<_>>();
    let pool = open_pool(&paths);
    let index = pool
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "logical")
        .unwrap();
    let saved = pool.metadata_plan();
    let reopened = saved.reopen(readers(&paths), vec![0; paths.len()]).unwrap();
    let reversed = paths.iter().cloned().rev().collect::<Vec<_>>();
    let reordered = saved
        .reopen(readers(&reversed), vec![0; reversed.len()])
        .unwrap();
    let range = NativeLvRange::new(1024, 4096).unwrap();
    assert_eq!(
        saved.plan_volume_read(index, range).unwrap(),
        reopened.plan_volume_read(index, range).unwrap()
    );
    assert_eq!(
        saved.plan_volume_read(index, range).unwrap(),
        reordered.plan_volume_read(index, range).unwrap()
    );
    assert!(matches!(
        saved.plan_volume_read(index, NativeLvRange::new(80 * 1024 * 1024, 1).unwrap()),
        Err(NativeLvReadPlanError::OutOfBounds)
    ));
    assert!(saved
        .plan_volume_read(index, NativeLvRange::new(80 * 1024 * 1024, 0).unwrap())
        .unwrap()
        .spans
        .is_empty());
}

#[test]
fn native_thin_planning_declares_metadata_demand_and_resolves_admitted_pool_bytes() {
    let root = workspace();
    let path = fixture("thin/pv", root.path());
    let pool = open_pool(std::slice::from_ref(&path));
    let index = pool
        .list_volumes()
        .iter()
        .position(|volume| volume.name == "thin")
        .unwrap();
    assert_eq!(
        pool.volume_group().logical_volumes[index].role,
        LvRole::ThinVolume
    );
    let requested = NativeLvRange::new(0, 8).unwrap();
    let metadata = pool.metadata_plan();
    let plan = pool.plan_volume_read(index, requested).unwrap();
    assert_eq!(plan.requested, requested);
    assert_eq!(plan.lv_uuid, pool.list_volumes()[index].uuid);
    let witness = plan.thin_witness.as_ref().unwrap();
    assert_eq!(witness.transaction_id, 1);
    assert_eq!(witness.device_id, 1);
    assert_eq!(witness.data_block_size, 65536);
    assert_eq!(witness.mapped_blocks, 9);
    assert!(!witness.metadata_spans.is_empty());
    assert_eq!(
        plan,
        pool.plan_volume_read_with_limits(index, requested, NativeLvReadPlanLimits::STANDARD)
            .unwrap()
    );
    for result in [
        metadata.plan_volume_read(index, requested),
        metadata.plan_volume_read_with_limits(index, requested, NativeLvReadPlanLimits::STANDARD),
    ] {
        let Err(NativeLvReadPlanError::MetadataReadRequired { demand }) = result else {
            panic!("metadata-only thin planning must return its exact metadata demand");
        };
        assert_eq!(demand.continuation.requested, requested);
        assert_eq!(demand.continuation.volume_index, index);
        assert_eq!(demand.continuation.lv_uuid, plan.lv_uuid);
        assert_eq!(demand.continuation.vg_uuid, plan.vg_uuid);
        assert_eq!(demand.continuation.vg_seqno, plan.vg_seqno);
        assert_eq!(demand.expected_transaction_id, witness.transaction_id);
        assert_eq!(demand.device_id, witness.device_id);
        assert_eq!(demand.pool_lv_uuid, witness.pool_lv_uuid);
        assert_eq!(demand.data_lv_uuid, witness.data_lv_uuid);
        assert_eq!(demand.metadata_view.lv_uuid, witness.metadata_lv_uuid);
        assert_eq!(demand.metadata_view.requested.start, 0);
        assert_eq!(demand.metadata_view.requested.length, 4 * 1024 * 1024);
        assert!(!demand.metadata_view.spans.is_empty());
        assert!(demand
            .metadata_view
            .spans
            .iter()
            .all(|span| matches!(span.target, NativeLvReadTarget::PhysicalVolume { .. })));
        assert_eq!(
            plan,
            pool.continue_thin_volume_read(&demand, NativeLvReadPlanLimits::STANDARD)
                .unwrap()
        );
    }
    let planned = execute_plan(&plan, std::slice::from_ref(&path));
    let mut reader = pool.open_volume_reader(index).unwrap();
    let mut actual = [0; 8];
    reader.read_exact(&mut actual).unwrap();
    assert_eq!(planned, actual);
    reader.seek(SeekFrom::Start(0)).unwrap();
    let mut digest = Sha256::new();
    let mut bytes = vec![0; 64 * 1024];
    loop {
        let count = reader.read(&mut bytes).unwrap();
        if count == 0 {
            break;
        }
        digest.update(&bytes[..count]);
    }
    assert_eq!(
        hex::encode(digest.finalize()),
        "102d72659401e467c573ae25c7bc268b617345e16f7b9d23e5fb513f707d82a8"
    );
}

#[test]
fn mathematical_stripes_use_the_same_segment_mapping_as_the_reader() {
    let group = group();
    let volume = lv(
        "striped",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 1,
        },
        vec![pv("pv0", 0), pv("pv1", 0)],
        2,
    );
    let offsets = vec![("pv0".into(), 4096), ("pv1".into(), 8192)];
    let plan = plan_mapped_volume_read(
        &group,
        &volume,
        &offsets,
        NativeLvRange::new(256, 1536).unwrap(),
    )
    .unwrap();
    let actual = plan
        .spans
        .iter()
        .map(|span| match &span.target {
            NativeLvReadTarget::PhysicalVolume {
                pv_index,
                source_range,
                ..
            } => (
                span.logical_range.start,
                span.logical_range.length,
                *pv_index,
                source_range.start,
            ),
            _ => unreachable!(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            (256, 256, 0, 4352),
            (512, 512, 1, 8192),
            (1024, 512, 0, 4608),
            (1536, 256, 1, 8704)
        ]
    );
}

#[test]
fn mathematical_nested_lv_path_preserves_each_intermediate_coordinate() {
    let mut group = group();
    let inner = lv("inner", SegmentType::Linear, vec![pv("pv1", 2)], 3);
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "inner".into(),
            start_extent: 1,
        }],
        2,
    );
    group.logical_volumes = vec![inner, outer.clone()];
    let plan = plan_mapped_volume_read(
        &group,
        &outer,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        NativeLvRange::new(512, 512).unwrap(),
    )
    .unwrap();
    assert_eq!(plan.spans.len(), 1);
    let span = &plan.spans[0];
    assert_eq!(
        span.lv_path
            .iter()
            .map(|step| (step.lv_uuid.as_str(), step.range.start, step.range.length))
            .collect::<Vec<_>>(),
        vec![("outer-uuid", 512, 512), ("inner-uuid", 1536, 512)]
    );
    assert!(
        matches!(&span.target, NativeLvReadTarget::PhysicalVolume {pv_index:1,source_range,..}
        if *source_range == NativeLvRange::new(11776,512).unwrap())
    );
}

#[test]
fn mathematical_three_level_path_preserves_independent_coordinate_shifts() {
    let mut group = group();
    let inner = lv("inner", SegmentType::Linear, vec![pv("pv1", 2)], 4);
    let middle = lv(
        "middle",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "inner".into(),
            start_extent: 1,
        }],
        3,
    );
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "middle".into(),
            start_extent: 1,
        }],
        2,
    );
    group.logical_volumes = vec![inner, middle, outer.clone()];
    let plan = plan_mapped_volume_read(
        &group,
        &outer,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        NativeLvRange::new(256, 512).unwrap(),
    )
    .unwrap();
    let span = &plan.spans[0];
    assert_eq!(
        span.lv_path
            .iter()
            .map(|step| (step.lv_uuid.as_str(), step.range.start, step.range.length))
            .collect::<Vec<_>>(),
        vec![
            ("outer-uuid", 256, 512),
            ("middle-uuid", 1280, 512),
            ("inner-uuid", 2304, 512),
        ]
    );
    assert!(matches!(
        &span.target,
        NativeLvReadTarget::PhysicalVolume { source_range, .. }
            if *source_range == NativeLvRange::new(12544, 512).unwrap()
    ));
}

#[test]
fn unknown_areas_and_unsupported_segments_cannot_become_physical_ranges() {
    let group = group();
    for (kind, area) in [
        (SegmentType::CacheVolume, pv("pv0", 0)),
        (SegmentType::Snapshot, pv("pv0", 0)),
        (
            SegmentType::Linear,
            SegmentArea::Unassigned { start_extent: 0 },
        ),
    ] {
        let volume = lv("unsupported", kind, vec![area], 1);
        assert!(matches!(
            plan_mapped_volume_read(
                &group,
                &volume,
                &[("pv0".into(), 4096)],
                NativeLvRange::new(0, 512).unwrap()
            ),
            Err(NativeLvReadPlanError::Unsupported { .. })
        ));
    }
}

#[test]
fn mathematical_overflow_missing_pv_and_incomplete_mapping_are_rejected() {
    let mut group = group();
    let mut volume = lv("linear", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    assert!(NativeLvRange::new(u64::MAX, 1).is_err());
    assert!(plan_mapped_volume_read(
        &group,
        &volume,
        &[("pv0".into(), u64::MAX - 512)],
        NativeLvRange::new(0, 512).unwrap()
    )
    .is_err());
    assert!(
        plan_mapped_volume_read(&group, &volume, &[], NativeLvRange::new(0, 512).unwrap()).is_err()
    );
    volume.size_bytes += 1;
    assert!(plan_mapped_volume_read(
        &group,
        &volume,
        &[("pv0".into(), 4096)],
        NativeLvRange::new(0, 512).unwrap()
    )
    .is_err());
    group.extent_size = u64::MAX;
    assert!(plan_mapped_volume_read(
        &group,
        &volume,
        &[("pv0".into(), 4096)],
        NativeLvRange::new(0, 512).unwrap()
    )
    .is_err());
}

#[test]
fn mathematical_mapping_refuses_pv_capacity_overrun_and_cyclic_lv_dependencies() {
    let mut group = group();
    let volume = lv("outside", SegmentType::Linear, vec![pv("pv0", 32)], 1);
    assert!(matches!(
        plan_mapped_volume_read(
            &group,
            &volume,
            &[("pv0".into(), 4096)],
            NativeLvRange::new(0, 512).unwrap(),
        ),
        Err(NativeLvReadPlanError::OutOfBounds)
    ));
    let cyclic = lv(
        "cycle",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "cycle".into(),
            start_extent: 0,
        }],
        1,
    );
    group.logical_volumes = vec![cyclic.clone()];
    assert!(matches!(
        plan_mapped_volume_read(
            &group,
            &cyclic,
            &[("pv0".into(), 4096)],
            NativeLvRange::new(0, 512).unwrap(),
        ),
        Err(NativeLvReadPlanError::Native(
            fs_lvm::LvmError::MetadataParseError { .. }
        ))
    ));
}

#[test]
fn mathematical_shared_window_preserves_boundary_coordinates_and_rejects_overflow() {
    use fs_lvm::segment::{map_extent_window, LvExtent};

    let extents = [
        LvExtent {
            logical_start: 0,
            physical_offset: 4096,
            length: 512,
            pv_index: 0,
        },
        LvExtent {
            logical_start: 512,
            physical_offset: 8192,
            length: 512,
            pv_index: 1,
        },
    ];
    let before = map_extent_window(&extents, 511, 2).unwrap();
    assert_eq!(
        (before.logical_start, before.length, before.physical_offset),
        (511, 1, 4607)
    );
    let boundary = map_extent_window(&extents, 512, 2).unwrap();
    assert_eq!(
        (boundary.pv_index, boundary.physical_offset, boundary.length),
        (1, 8192, 2)
    );
    assert!(map_extent_window(&extents, 1024, 1).is_err());
    assert!(map_extent_window(&extents, 0, u64::MAX).is_ok());
    assert!(map_extent_window(&extents, 1, u64::MAX).is_err());
    let overflowing = [LvExtent {
        logical_start: 0,
        physical_offset: u64::MAX,
        length: 2,
        pv_index: 0,
    }];
    assert!(map_extent_window(&overflowing, 0, 1).is_err());
}

#[test]
fn mathematical_striped_lv_over_striped_lv_preserves_each_leaf_coordinate() {
    let mut group = group();
    let striped = SegmentType::Striped {
        stripe_count: 2,
        stripe_size: 1,
    };
    let inner = lv(
        "inner",
        striped.clone(),
        vec![pv("pv0", 2), pv("pv1", 3)],
        4,
    );
    let outer = lv(
        "outer",
        striped,
        vec![
            SegmentArea::LogicalVolume {
                name: "inner".into(),
                start_extent: 1,
            },
            pv("pv0", 8),
        ],
        2,
    );
    group.logical_volumes = vec![inner, outer.clone()];
    let plan = plan_mapped_volume_read(
        &group,
        &outer,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        NativeLvRange::new(256, 1536).unwrap(),
    )
    .unwrap();
    let expected = [
        (256, 256, 0, 6912, Some(1280)),
        (512, 512, 0, 12288, None),
        (1024, 512, 1, 11776, Some(1536)),
        (1536, 256, 0, 12800, None),
    ];
    assert_eq!(plan.spans.len(), expected.len());
    for (span, (start, length, pv_index, physical_start, inner_start)) in
        plan.spans.iter().zip(expected)
    {
        assert_eq!(
            span.logical_range,
            NativeLvRange::new(start, length).unwrap()
        );
        assert_eq!(span.lv_path[0].lv_uuid, "outer-uuid");
        assert_eq!(span.lv_path[0].range, span.logical_range);
        let NativeLvReadTarget::PhysicalVolume {
            pv_index: actual_index,
            source_range,
            ..
        } = &span.target
        else {
            panic!("striped LV must resolve to native PV bytes");
        };
        assert_eq!(*actual_index, pv_index);
        assert_eq!(
            *source_range,
            NativeLvRange::new(physical_start, length).unwrap()
        );
        match inner_start {
            Some(coordinate) => {
                assert_eq!(span.lv_path.len(), 2);
                assert_eq!(span.lv_path[1].lv_uuid, "inner-uuid");
                assert_eq!(
                    span.lv_path[1].range,
                    NativeLvRange::new(coordinate, length).unwrap()
                );
            }
            None => assert_eq!(span.lv_path.len(), 1),
        }
    }
}

#[test]
fn mathematical_nested_lv_rejects_ambiguous_or_incomplete_child_layouts() {
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "inner".into(),
            start_extent: 0,
        }],
        1,
    );
    let mut overlapping = lv("inner", SegmentType::Linear, vec![pv("pv0", 0)], 2);
    let mut second = lv("second", SegmentType::Linear, vec![pv("pv1", 0)], 1)
        .segments
        .remove(0);
    second.start_extent = 1;
    overlapping.segments.push(second.clone());
    overlapping.size_bytes = 3 * 1024;
    let mut gapped = lv("inner", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    second.start_extent = 2;
    gapped.segments.push(second);
    gapped.size_bytes = 3 * 1024;
    let mut wrong_size = lv("inner", SegmentType::Linear, vec![pv("pv0", 0)], 2);
    wrong_size.size_bytes = 1024;
    for inner in [overlapping, gapped, wrong_size] {
        let mut group = group();
        group.logical_volumes = vec![inner, outer.clone()];
        let range = NativeLvRange::new(0, 512).unwrap();
        assert!(matches!(
            plan_mapped_volume_read(
                &group,
                &outer,
                &[("pv0".into(), 4096), ("pv1".into(), 8192)],
                range,
            ),
            Err(NativeLvReadPlanError::Native(
                fs_lvm::LvmError::MetadataParseError { .. }
            ))
        ));
    }
}

#[test]
fn mathematical_stripes_without_resolved_areas_return_an_error() {
    let mut volume = lv(
        "striped",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 1,
        },
        vec![],
        2,
    );
    volume.segments[0].stripes = vec![("pv0".into(), 0), ("pv1".into(), 0)];
    assert!(matches!(
        plan_mapped_volume_read(
            &group(),
            &volume,
            &[("pv0".into(), 4096), ("pv1".into(), 8192)],
            NativeLvRange::new(0, 512).unwrap(),
        ),
        Err(NativeLvReadPlanError::Native(
            fs_lvm::LvmError::MetadataParseError { .. }
        ))
    ));
}

#[test]
fn mathematical_four_tib_stripes_seek_directly_to_two_requested_bytes() {
    let (group, volume) = large_striped_volume();
    let start = (1u64 << 42) - 513;
    let plan = plan_mapped_volume_read_with_limits(
        &group,
        &volume,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        NativeLvRange::new(start, 2).unwrap(),
        NativeLvReadPlanLimits {
            max_visits: 64,
            max_spans: 2,
        },
    )
    .unwrap();
    assert_eq!(plan.spans.len(), 2);
    for (span, (logical, pv_index, physical)) in plan.spans.iter().zip([
        (start, 0, 4096 + (1u64 << 41) - 1),
        (start + 1, 1, 8192 + (1u64 << 41) - 512),
    ]) {
        assert_eq!(span.logical_range, NativeLvRange::new(logical, 1).unwrap());
        assert_eq!(span.lv_path.len(), 1);
        assert_eq!(span.lv_path[0].range, span.logical_range);
        assert!(matches!(
            &span.target,
            NativeLvReadTarget::PhysicalVolume {
                pv_index: actual_index,
                source_range,
                ..
            } if *actual_index == pv_index
                && *source_range == NativeLvRange::new(physical, 1).unwrap()
        ));
    }
}

#[test]
fn mathematical_large_nested_lv_propagates_only_its_requested_child_range() {
    let (mut group, inner) = large_striped_volume();
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: inner.name.clone(),
            start_extent: 1,
        }],
        (1u64 << 32) - 1,
    );
    group.logical_volumes = vec![inner, outer.clone()];
    let start = outer.size_bytes - 513;
    let plan = plan_mapped_volume_read_with_limits(
        &group,
        &outer,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        NativeLvRange::new(start, 2).unwrap(),
        NativeLvReadPlanLimits {
            max_visits: 128,
            max_spans: 2,
        },
    )
    .unwrap();
    assert_eq!(plan.spans.len(), 2);
    for (index, span) in plan.spans.iter().enumerate() {
        let logical = start + index as u64;
        assert_eq!(span.lv_path.len(), 2);
        assert_eq!(span.lv_path[0].lv_uuid, "outer-uuid");
        assert_eq!(
            span.lv_path[0].range,
            NativeLvRange::new(logical, 1).unwrap()
        );
        assert_eq!(span.lv_path[1].lv_uuid, "large-uuid");
        assert_eq!(
            span.lv_path[1].range,
            NativeLvRange::new(logical + 1024, 1).unwrap()
        );
    }
    assert!(matches!(
        &plan.spans[0].target,
        NativeLvReadTarget::PhysicalVolume { source_range, .. }
            if source_range.start == 4096 + (1u64 << 41) - 1
    ));
    assert!(matches!(
        &plan.spans[1].target,
        NativeLvReadTarget::PhysicalVolume { source_range, .. }
            if source_range.start == 8192 + (1u64 << 41) - 512
    ));
}

#[test]
fn mathematical_mapping_limits_refuse_traversal_output_and_invalid_limits() {
    let (group, volume) = large_striped_volume();
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    let range = NativeLvRange::new(511, 2).unwrap();
    assert!(matches!(
        plan_mapped_volume_read_with_limits(
            &group,
            &volume,
            &offsets,
            range,
            NativeLvReadPlanLimits {
                max_visits: 1,
                max_spans: 2
            },
        ),
        Err(NativeLvReadPlanError::TraversalLimit)
    ));
    assert!(matches!(
        plan_mapped_volume_read_with_limits(
            &group,
            &volume,
            &offsets,
            range,
            NativeLvReadPlanLimits {
                max_visits: 64,
                max_spans: 1
            },
        ),
        Err(NativeLvReadPlanError::SpanLimit)
    ));
    for limits in [
        NativeLvReadPlanLimits {
            max_visits: 0,
            max_spans: 1,
        },
        NativeLvReadPlanLimits {
            max_visits: 1,
            max_spans: 0,
        },
    ] {
        assert!(matches!(
            plan_mapped_volume_read_with_limits(&group, &volume, &offsets, range, limits),
            Err(NativeLvReadPlanError::InvalidLimits)
        ));
    }
}

#[test]
fn mathematical_metadata_sorting_and_nested_range_checks_share_the_budget() {
    let mut volume = lv("many", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    for index in 1..16 {
        let mut segment = volume.segments[0].clone();
        segment.start_extent = index;
        volume.segments.push(segment);
    }
    volume.size_bytes = 16 * 1024;
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    assert!(matches!(
        plan_mapped_volume_read_with_limits(
            &group(),
            &volume,
            &offsets,
            NativeLvRange::new(0, 1).unwrap(),
            NativeLvReadPlanLimits {
                max_visits: 64,
                max_spans: 1,
            },
        ),
        Err(NativeLvReadPlanError::TraversalLimit)
    ));
    let mut group = group();
    group.logical_volumes = vec![lv("inner", SegmentType::Linear, vec![pv("pv0", 0)], 1)];
    let mut outer = lv("outer", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    let mut later = outer.segments[0].clone();
    later.start_extent = 1;
    later.areas = vec![SegmentArea::LogicalVolume {
        name: "inner".into(),
        start_extent: 1,
    }];
    outer.segments.push(later);
    outer.size_bytes = 2048;
    for length in [0, 1] {
        assert!(matches!(
            plan_mapped_volume_read(
                &group,
                &outer,
                &offsets,
                NativeLvRange::new(0, length).unwrap(),
            ),
            Err(NativeLvReadPlanError::OutOfBounds)
        ));
    }
}

#[test]
fn mathematical_partial_last_stripe_validates_exact_member_capacities() {
    let mut group = group();
    group.physical_volumes[0].pe_count = 3;
    group.physical_volumes[1].pe_count = 2;
    let volume = lv(
        "partial",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 3,
        },
        vec![pv("pv0", 0), pv("pv1", 0)],
        5,
    );
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    let plan = plan_mapped_volume_read(
        &group,
        &volume,
        &offsets,
        NativeLvRange::new(5119, 1).unwrap(),
    )
    .unwrap();
    assert_eq!(plan.spans.len(), 1);
    assert!(matches!(
        &plan.spans[0].target,
        NativeLvReadTarget::PhysicalVolume { pv_index: 1, source_range, .. }
            if *source_range == NativeLvRange::new(10239, 1).unwrap()
    ));
    for (start, length, index, physical) in [
        (0, 1536, 0, 4096),
        (1536, 1536, 1, 8192),
        (3072, 1536, 0, 5632),
        (4608, 512, 1, 9728),
    ] {
        let requested = NativeLvRange::new(start, length).unwrap();
        let plan = plan_mapped_volume_read(&group, &volume, &offsets, requested).unwrap();
        assert_eq!(plan.requested, requested);
        assert_eq!(plan.spans.len(), 1);
        assert_eq!(plan.spans[0].logical_range, requested);
        assert!(matches!(
            &plan.spans[0].target,
            NativeLvReadTarget::PhysicalVolume { pv_index, source_range, .. }
                if *pv_index == index
                    && *source_range == NativeLvRange::new(physical, length).unwrap()
        ));
    }
    group.physical_volumes[1].pe_count = 1;
    assert!(matches!(
        plan_mapped_volume_read(&group, &volume, &offsets, NativeLvRange::new(0, 1).unwrap()),
        Err(NativeLvReadPlanError::OutOfBounds)
    ));
}

#[test]
fn mathematical_unrequested_segments_and_dependencies_are_validated_before_mapping() {
    let mut group = group();
    let mut volume = lv("outer", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    let mut second = lv("later", SegmentType::Linear, vec![pv("pv1", 32)], 1)
        .segments
        .remove(0);
    second.start_extent = 1;
    volume.size_bytes = 2048;
    volume.segments.push(second);
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    assert!(matches!(
        plan_mapped_volume_read(&group, &volume, &offsets, NativeLvRange::new(0, 1).unwrap()),
        Err(NativeLvReadPlanError::OutOfBounds)
    ));
    let unsupported = lv("later", SegmentType::CacheVolume, vec![], 1);
    group.logical_volumes = vec![unsupported];
    volume.segments[1].areas = vec![SegmentArea::LogicalVolume {
        name: "later".into(),
        start_extent: 0,
    }];
    assert!(matches!(
        plan_mapped_volume_read(&group, &volume, &offsets, NativeLvRange::new(0, 1).unwrap()),
        Err(NativeLvReadPlanError::Unsupported { .. })
    ));
}

#[test]
fn mathematical_stripe_boundaries_match_explicit_physical_coordinates() {
    let group = group();
    let volume = lv(
        "striped",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 1,
        },
        vec![pv("pv0", 2), pv("pv1", 3)],
        4,
    );
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    for (start, index, physical) in [
        (0, 0, 6144),
        (1, 0, 6145),
        (511, 0, 6655),
        (512, 1, 11264),
        (1023, 1, 11775),
        (2047, 1, 12287),
        (4095, 1, 13311),
    ] {
        let requested = NativeLvRange::new(start, 1).unwrap();
        let plan = plan_mapped_volume_read(&group, &volume, &offsets, requested).unwrap();
        assert_eq!(plan.requested, requested);
        assert_eq!(plan.spans.len(), 1);
        assert_eq!(plan.spans[0].logical_range, requested);
        assert!(matches!(
            &plan.spans[0].target,
            NativeLvReadTarget::PhysicalVolume { pv_index, source_range, .. }
                if *pv_index == index
                    && *source_range == NativeLvRange::new(physical, 1).unwrap()
        ));
    }
}

#[test]
fn mathematical_three_member_stripes_restart_at_each_segment_start() {
    let mut group = group();
    group.physical_volumes.push(PvMeta {
        name: "pv2".into(),
        uuid: "pv-2-uuid".into(),
        pe_start: 0,
        pe_count: 32,
    });
    let mut volume = lv("multi", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    let mut striped = lv(
        "member",
        SegmentType::Striped {
            stripe_count: 3,
            stripe_size: 1,
        },
        vec![pv("pv0", 2), pv("pv1", 3), pv("pv2", 4)],
        3,
    )
    .segments
    .remove(0);
    striped.start_extent = 1;
    volume.segments.push(striped);
    volume.size_bytes = 4096;
    let plan = plan_mapped_volume_read(
        &group,
        &volume,
        &[
            ("pv0".into(), 4096),
            ("pv1".into(), 8192),
            ("pv2".into(), 16384),
        ],
        NativeLvRange::new(2559, 514).unwrap(),
    )
    .unwrap();
    let expected = [
        (2559, 1, 2, 20991),
        (2560, 512, 0, 6656),
        (3072, 1, 1, 11776),
    ];
    assert_eq!(plan.spans.len(), expected.len());
    for (span, (start, length, index, physical)) in plan.spans.iter().zip(expected) {
        assert_eq!(
            span.logical_range,
            NativeLvRange::new(start, length).unwrap()
        );
        assert_eq!(span.lv_path[0].range, span.logical_range);
        assert!(matches!(
            &span.target,
            NativeLvReadTarget::PhysicalVolume { pv_index, source_range, .. }
                if *pv_index == index
                    && *source_range == NativeLvRange::new(physical, length).unwrap()
        ));
    }
}

#[test]
fn mathematical_vg_metadata_budget_accumulates_across_independent_direct_lvs() {
    let mut group = group();
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    let limits = NativeLvReadPlanLimits {
        max_visits: 16,
        max_spans: 1,
    };
    let roots = (0..8)
        .map(|index| {
            lv(
                &format!("root{index}"),
                SegmentType::Linear,
                vec![pv("pv0", index)],
                1,
            )
        })
        .collect::<Vec<_>>();
    for root in &roots {
        group.logical_volumes = vec![root.clone()];
        validate_direct_metadata(&group, &offsets, &[32 * 1024; 2], limits).unwrap();
    }
    group.logical_volumes = roots;
    assert!(matches!(
        validate_direct_metadata(&group, &offsets, &[32 * 1024; 2], limits),
        Err(LvmError::MappingTraversalLimit)
    ));
}

#[test]
fn mathematical_vg_metadata_context_reuses_a_shared_complete_child_layout() {
    let mut group = group();
    let mut child = lv("child", SegmentType::Linear, vec![pv("pv0", 0)], 1);
    child.role = LvRole::Internal;
    for index in 1..16 {
        let mut segment = child.segments[0].clone();
        segment.start_extent = index;
        segment.areas = vec![pv("pv0", index)];
        child.segments.push(segment);
    }
    child.size_bytes = 16 * 1024;
    let mut volumes = vec![child];
    for index in 0..4 {
        volumes.push(lv(
            &format!("root{index}"),
            SegmentType::Linear,
            vec![SegmentArea::LogicalVolume {
                name: "child".into(),
                start_extent: 0,
            }],
            16,
        ));
    }
    group.logical_volumes = volumes;
    validate_direct_metadata(
        &group,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        &[32 * 1024; 2],
        NativeLvReadPlanLimits {
            max_visits: 600,
            max_spans: 1,
        },
    )
    .unwrap();
}

#[test]
fn mathematical_vg_validation_does_not_expand_any_large_striped_root() {
    let (mut group, volume) = large_striped_volume();
    group.logical_volumes = (0..3)
        .map(|index| {
            let mut root = volume.clone();
            root.name = format!("large{index}");
            root.uuid = format!("large{index}-uuid");
            root
        })
        .collect();
    validate_direct_metadata(
        &group,
        &[("pv0".into(), 4096), ("pv1".into(), 8192)],
        &[1u64 << 42; 2],
        NativeLvReadPlanLimits {
            max_visits: 96,
            max_spans: 1,
        },
    )
    .unwrap();
}

#[test]
fn mathematical_vg_validation_preserves_unsupported_child_identity_and_path() {
    let mut group = group();
    let child = lv("cache", SegmentType::CacheVolume, vec![], 1);
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "cache".into(),
            start_extent: 0,
        }],
        1,
    );
    group.logical_volumes = vec![child, outer.clone()];
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    assert!(matches!(
        validate_direct_metadata(
            &group,
            &offsets,
            &[32 * 1024; 2],
            NativeLvReadPlanLimits::STANDARD,
        ),
        Err(LvmError::UnsupportedSegment { lv_name, seg_type })
            if lv_name == "cache" && seg_type.contains("outer -> cache")
    ));
    assert!(matches!(
        plan_mapped_volume_read(&group, &outer, &offsets, NativeLvRange::new(0, 1).unwrap()),
        Err(NativeLvReadPlanError::Unsupported { lv_uuid, feature })
            if lv_uuid == "outer-uuid" && feature.contains("outer -> cache")
    ));
}

#[test]
fn mathematical_vg_validation_preserves_nested_thin_classification_and_path() {
    let mut group = group();
    let mut thin = lv("thin", SegmentType::ThinVolume, vec![], 1);
    thin.role = LvRole::ThinVolume;
    let outer = lv(
        "outer",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "thin".into(),
            start_extent: 0,
        }],
        1,
    );
    group.logical_volumes = vec![thin.clone()];
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    validate_direct_metadata(
        &group,
        &offsets,
        &[32 * 1024; 2],
        NativeLvReadPlanLimits::STANDARD,
    )
    .unwrap();
    group.logical_volumes.push(outer.clone());
    assert!(matches!(
        validate_direct_metadata(
            &group,
            &offsets,
            &[32 * 1024; 2],
            NativeLvReadPlanLimits::STANDARD,
        ),
        Err(LvmError::UnsupportedSegment { lv_name, seg_type })
            if lv_name == "thin" && seg_type.contains("outer -> thin")
    ));
    assert!(matches!(
        plan_mapped_volume_read(&group, &outer, &offsets, NativeLvRange::new(0, 1).unwrap()),
        Err(NativeLvReadPlanError::ThinMetadataRequired)
    ));
}

#[test]
fn mathematical_label_capacity_limits_used_extents_and_allows_unused_metadata_tail() {
    let mut group = group();
    group.logical_volumes = vec![lv("used", SegmentType::Linear, vec![pv("pv0", 0)], 1)];
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    validate_direct_metadata(
        &group,
        &offsets,
        &[1024, 0],
        NativeLvReadPlanLimits::STANDARD,
    )
    .unwrap();
    assert!(matches!(
        validate_direct_metadata(
            &group,
            &offsets,
            &[1023, 0],
            NativeLvReadPlanLimits::STANDARD,
        ),
        Err(LvmError::MetadataParseError { .. })
    ));
    group.physical_volumes[0].pe_count = 0;
    assert!(validate_direct_metadata(
        &group,
        &offsets,
        &[1024, 0],
        NativeLvReadPlanLimits::STANDARD,
    )
    .is_err());
}

#[test]
fn mathematical_nested_label_validation_checks_only_the_referenced_child_range() {
    let mut group = group();
    let mut child = lv("child", SegmentType::Linear, vec![pv("pv0", 0)], 2);
    child.role = LvRole::Internal;
    let mut root = lv(
        "root",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "child".into(),
            start_extent: 0,
        }],
        1,
    );
    group.logical_volumes = vec![child.clone(), root.clone()];
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    validate_direct_metadata(
        &group,
        &offsets,
        &[1024, 0],
        NativeLvReadPlanLimits::STANDARD,
    )
    .unwrap();
    root.segments[0].areas = vec![SegmentArea::LogicalVolume {
        name: "child".into(),
        start_extent: 1,
    }];
    group.logical_volumes = vec![child, root];
    assert!(validate_direct_metadata(
        &group,
        &offsets,
        &[1024, 0],
        NativeLvReadPlanLimits::STANDARD,
    )
    .is_err());
}

#[test]
fn mathematical_nested_stripe_label_bounds_use_exact_partial_member_intervals() {
    let mut group = group();
    let mut child = lv(
        "child",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 3,
        },
        vec![pv("pv0", 0), pv("pv1", 0)],
        5,
    );
    child.role = LvRole::Internal;
    let root = lv(
        "root",
        SegmentType::Linear,
        vec![SegmentArea::LogicalVolume {
            name: "child".into(),
            start_extent: 2,
        }],
        1,
    );
    group.logical_volumes = vec![child, root];
    let offsets = [("pv0".into(), 4096), ("pv1".into(), 8192)];
    validate_direct_metadata(
        &group,
        &offsets,
        &[0, 1536],
        NativeLvReadPlanLimits::STANDARD,
    )
    .unwrap();
    assert!(validate_direct_metadata(
        &group,
        &offsets,
        &[0, 1535],
        NativeLvReadPlanLimits::STANDARD,
    )
    .is_err());
}

fn large_striped_volume() -> (VolumeGroup, LvMeta) {
    let mut group = group();
    for pv in &mut group.physical_volumes {
        pv.pe_count = 1u64 << 32;
    }
    let volume = lv(
        "large",
        SegmentType::Striped {
            stripe_count: 2,
            stripe_size: 1,
        },
        vec![pv("pv0", 0), pv("pv1", 0)],
        1u64 << 32,
    );
    (group, volume)
}

fn group() -> VolumeGroup {
    VolumeGroup {
        name: "mathematical-vg".into(),
        id: "vg-uuid".into(),
        seqno: 1,
        extent_size: 2,
        physical_volumes: (0..2)
            .map(|index| PvMeta {
                name: format!("pv{index}"),
                uuid: format!("pv-{index}-uuid"),
                pe_start: 0,
                pe_count: 32,
            })
            .collect(),
        logical_volumes: vec![],
    }
}

fn lv(name: &str, kind: SegmentType, areas: Vec<SegmentArea>, extents: u64) -> LvMeta {
    LvMeta {
        name: name.into(),
        uuid: format!("{name}-uuid"),
        role: LvRole::Public,
        status: vec![],
        size_bytes: extents * 1024,
        segments: vec![SegmentMeta {
            start_extent: 0,
            extent_count: extents,
            seg_type: kind,
            stripes: vec![],
            areas,
            dependencies: SegmentDependencies::default(),
        }],
    }
}

fn pv(name: &str, start_extent: u64) -> SegmentArea {
    SegmentArea::PhysicalVolume {
        name: name.into(),
        start_extent,
    }
}

fn fixture(name: &str, root: &Path) -> PathBuf {
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native")
        .join(format!("{name}.raw.gz"));
    let path = root.join(format!("{}.raw", name.replace('/', "-")));
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(input).unwrap()),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    path
}

fn workspace() -> tempfile::TempDir {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/lvm-read-plan");
    std::fs::create_dir_all(&path).unwrap();
    tempfile::tempdir_in(path).unwrap()
}

fn readers(paths: &[PathBuf]) -> Vec<Box<dyn EvidenceReader>> {
    paths
        .iter()
        .map(|path| Box::new(RawImageReader::open(path).unwrap()) as Box<dyn EvidenceReader>)
        .collect()
}

fn open_pool(paths: &[PathBuf]) -> LvmPool {
    LvmPool::discover(readers(paths), vec![0; paths.len()]).unwrap()
}

fn pv_order(pool: &LvmPool, paths: &[PathBuf]) -> Vec<PathBuf> {
    let labels = paths
        .iter()
        .map(|path| {
            let mut reader = RawImageReader::open(path).unwrap();
            (
                fs_lvm::label::parse_pv_label(&mut reader, 0)
                    .unwrap()
                    .pv_uuid,
                path,
            )
        })
        .collect::<Vec<_>>();
    pool.volume_group()
        .physical_volumes
        .iter()
        .map(|pv| {
            labels
                .iter()
                .find(|(uuid, _)| uuid.replace('-', "") == pv.uuid.replace('-', ""))
                .unwrap()
                .1
                .clone()
        })
        .collect()
}

fn execute_plan(plan: &NativeLvReadPlan, paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for span in &plan.spans {
        let NativeLvReadTarget::PhysicalVolume {
            pv_index,
            source_range,
            ..
        } = &span.target
        else {
            panic!("expected actual PV")
        };
        let mut file = File::open(&paths[*pv_index]).unwrap();
        file.seek(SeekFrom::Start(source_range.start)).unwrap();
        let mut part = vec![0; source_range.length as usize];
        file.read_exact(&mut part).unwrap();
        bytes.extend(part);
    }
    bytes
}
