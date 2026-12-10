use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use evidence_core::{EvidenceReader, RawImageReader, ReaderInfo};
use fs_lvm::mdraid::{
    probe_superblock,
    read_plan::{
        MdHelperRole, MdReadLeaf, MdReadOperation, MdReadPlan, MdReadPlanError, MdReadStep,
        MdRecoveryAlgorithm, MAX_MD_READ_PLAN_INPUTS, MAX_MD_READ_PLAN_STEPS, MD_READ_PLAN_VERSION,
    },
    MdRaidError, MdRaidLayout, MdRaidMember, MdRaidMemberMetadata, MdRaidReader, MdRaidSuperblock,
};

struct ReadEvent {
    slot: u32,
    offset: u64,
    bytes: Vec<u8>,
}

// Records real RAW member reads without replacing the underlying bytes or failures.
struct TracedRawReader {
    inner: RawImageReader,
    slot: u32,
    events: Arc<Mutex<Vec<ReadEvent>>>,
}

impl Read for TracedRawReader {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let offset = self.inner.stream_position()?;
        let count = self.inner.read(output)?;
        if count > 0 {
            self.events.lock().unwrap().push(ReadEvent {
                slot: self.slot,
                offset,
                bytes: output[..count].to_vec(),
            });
        }
        Ok(count)
    }
}

impl Seek for TracedRawReader {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(position)
    }
}

impl EvidenceReader for TracedRawReader {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
}

struct NativeArray {
    reader: MdRaidReader,
    members: BTreeMap<u32, (PathBuf, MdRaidSuperblock)>,
    events: Arc<Mutex<Vec<ReadEvent>>>,
    _workspace: tempfile::TempDir,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small/mdraid")
}

fn native(profile: &str, count: usize, missing: &[u32]) -> NativeArray {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-md-read-plan");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut members = BTreeMap::new();
    let mut readers = Vec::new();
    for index in 0..count {
        let compressed = File::open(
            fixtures()
                .join(profile)
                .join(format!("member-{index}.raw.gz")),
        )
        .unwrap();
        let path = workspace.path().join(format!("member-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(compressed),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        let mut raw = RawImageReader::open(&path).unwrap();
        let size = raw.info().size;
        let metadata = probe_superblock(&mut raw, size).unwrap().superblock;
        let slot = metadata.slot_index().unwrap();
        if !missing.contains(&slot) {
            members.insert(slot, (path, metadata.clone()));
            readers.push(MdRaidMember::new(
                metadata,
                Box::new(TracedRawReader {
                    inner: raw,
                    slot,
                    events: events.clone(),
                }),
            ));
        }
    }
    NativeArray {
        _workspace: workspace,
        reader: MdRaidReader::open(readers).unwrap(),
        members,
        events,
    }
}

fn leaves(step: &MdReadStep) -> Vec<&MdReadLeaf> {
    match &step.operation {
        MdReadOperation::Direct { input } => vec![input],
        MdReadOperation::CompareReadableReplicas {
            preferred_slot,
            copies,
        } => {
            assert_eq!(copies.first().unwrap().slot, *preferred_slot);
            copies.iter().collect()
        }
        MdReadOperation::Parity { target, recovery } => {
            assert_eq!(recovery.algorithm_version, MD_READ_PLAN_VERSION);
            if target.is_none() {
                assert!(
                    recovery
                        .helpers
                        .iter()
                        .any(|helper| matches!(helper.role, MdHelperRole::P))
                        || recovery
                            .helpers
                            .iter()
                            .any(|helper| matches!(helper.role, MdHelperRole::Q))
                );
            }
            target
                .iter()
                .chain(recovery.helpers.iter().map(|helper| &helper.input))
                .collect()
        }
    }
}

fn raw_bytes(array: &NativeArray, input: &MdReadLeaf) -> Vec<u8> {
    let (path, metadata) = &array.members[&input.slot];
    assert_eq!(input.device_uuid, metadata.device_uuid);
    assert!(input.source_offset >= metadata.data_offset_sectors * 512);
    assert!(
        input.source_offset + input.length
            <= (metadata.data_offset_sectors + metadata.data_size_sectors) * 512
    );
    let mut file = File::open(path).unwrap();
    file.seek(SeekFrom::Start(input.source_offset)).unwrap();
    let mut bytes = vec![0; input.length as usize];
    file.read_exact(&mut bytes).unwrap();
    bytes
}

fn validate_steps(array: &NativeArray, plan: &MdReadPlan, output: &[u8]) {
    let metadata = &array.members.values().next().unwrap().1;
    assert_eq!(plan.array_uuid, metadata.array_uuid);
    assert_eq!(plan.metadata_version, metadata.metadata_version);
    assert_eq!(plan.events, metadata.events);
    assert_eq!(plan.level, metadata.level);
    assert_eq!(plan.layout, metadata.layout);
    assert_eq!(plan.raid_disks, metadata.raid_disks);
    assert_eq!(plan.chunk_bytes, u64::from(metadata.chunk_sectors) * 512);
    let mut logical = plan.logical_start;
    let mut read_bytes = 0u64;
    for step in &plan.steps {
        assert_eq!(step.logical_start, logical);
        assert!(step.length > 0);
        let offset = (logical - plan.logical_start) as usize;
        let expected = &output[offset..offset + step.length as usize];
        for input in leaves(step) {
            assert_eq!(input.length, step.length);
            let bytes = raw_bytes(array, input);
            if !matches!(step.operation, MdReadOperation::Parity { .. }) {
                assert_eq!(bytes, expected);
            }
        }
        read_bytes += match &step.operation {
            MdReadOperation::Direct { input } => input.length,
            MdReadOperation::CompareReadableReplicas { copies, .. } => {
                copies.iter().map(|copy| copy.length).sum()
            }
            MdReadOperation::Parity {
                target: Some(target),
                ..
            } => {
                assert_eq!(raw_bytes(array, target), expected);
                target.length
            }
            MdReadOperation::Parity {
                target: None,
                recovery,
            } => {
                assert!(recovery
                    .missing_slots
                    .contains(&recovery.parameters.target_slot));
                recovery
                    .helpers
                    .iter()
                    .map(|helper| helper.input.length)
                    .sum()
            }
        };
        logical += step.length;
    }
    assert_eq!(logical, plan.logical_start + plan.length);
    assert_eq!(
        read_bytes,
        array
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.bytes.len() as u64)
            .sum::<u64>()
    );
}

fn check_range(
    array: &mut NativeArray,
    logical: u64,
    length: usize,
    oracle: Option<&[u8]>,
) -> MdReadPlan {
    array.reader.seek(SeekFrom::Start(137)).unwrap();
    array.events.lock().unwrap().clear();
    let plan = array.reader.plan_range(logical, length as u64).unwrap();
    assert_eq!(array.reader.stream_position().unwrap(), 137);
    assert!(array.events.lock().unwrap().is_empty());
    assert_eq!(plan.version, MD_READ_PLAN_VERSION);
    assert_eq!(plan.logical_size, array.reader.logical_size());
    assert_eq!(plan.logical_start, logical);
    assert_eq!(plan.length, length as u64);
    let mut output = vec![0; length];
    array.reader.seek(SeekFrom::Start(logical)).unwrap();
    array.reader.read_exact(&mut output).unwrap();
    if let Some(oracle) = oracle {
        assert_eq!(output, oracle[logical as usize..logical as usize + length]);
    }
    validate_steps(array, &plan, &output);
    for event in array.events.lock().unwrap().iter() {
        let matching = plan
            .steps
            .iter()
            .flat_map(leaves)
            .find(|input| {
                input.slot == event.slot
                    && input.source_offset <= event.offset
                    && event.offset + event.bytes.len() as u64 <= input.source_offset + input.length
            })
            .expect("actual native read is absent from the plan");
        let bytes = raw_bytes(array, matching);
        let offset = (event.offset - matching.source_offset) as usize;
        assert_eq!(event.bytes, bytes[offset..offset + event.bytes.len()]);
    }
    plan
}

#[test]
fn native_geometry_plans_match_readers_after_member_handles_are_released() {
    for (profile, count) in [
        ("linear-v12", 2),
        ("raid0-v12", 2),
        ("raid1-v10", 2),
        ("raid5-v11", 3),
        ("raid5-v090", 3),
        ("raid6-v12", 4),
        ("raid10-v12", 4),
    ] {
        let mut array = native(profile, count, &[]);
        array.reader.seek(SeekFrom::Start(917)).unwrap();
        let metadata = array
            .members
            .values()
            .map(|(path, metadata)| MdRaidMemberMetadata {
                superblock: metadata.clone(),
                reader_size: path.metadata().unwrap().len(),
            })
            .collect();
        let layout = MdRaidLayout::new(metadata).unwrap();
        let ranges = [(0, 256 * 1024), (256 * 1024, 256 * 1024), (4095, 8197)];
        let expected = ranges
            .iter()
            .map(|&(offset, length)| array.reader.plan_range(offset, length).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(array.reader.stream_position().unwrap(), 917);
        assert!(array.events.lock().unwrap().is_empty());
        drop(array.reader);
        for ((offset, length), expected) in ranges.into_iter().zip(expected) {
            assert_eq!(layout.plan_range(offset, length).unwrap(), expected);
        }
        assert!(array.events.lock().unwrap().is_empty());
    }
}

#[test]
fn native_geometry_admission_checks_member_sizes_and_event_versions_without_readers() {
    let array = native("raid0-v12", 2, &[]);
    let metadata = |changed_event: bool, short_member: bool| {
        array
            .members
            .iter()
            .map(|(slot, (path, metadata))| {
                let mut superblock = metadata.clone();
                if changed_event && *slot == 1 {
                    superblock.events += 1;
                }
                MdRaidMemberMetadata {
                    reader_size: if short_member && *slot == 1 {
                        metadata.data_offset_sectors * 512
                    } else {
                        path.metadata().unwrap().len()
                    },
                    superblock,
                }
            })
            .collect()
    };
    assert!(matches!(
        MdRaidLayout::new(metadata(true, false)),
        Err(MdRaidError::MetadataConflict(_))
    ));
    assert!(matches!(
        MdRaidLayout::new(metadata(false, true)),
        Err(MdRaidError::InvalidDataRange)
    ));
    assert!(array.events.lock().unwrap().is_empty());
}

#[test]
fn all_native_profiles_map_the_complete_oracle_and_real_member_reads() {
    let expected = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    for (profile, count) in [
        ("linear-v12", 2),
        ("raid0-v12", 2),
        ("raid1-v10", 2),
        ("raid5-v11", 3),
        ("raid5-v090", 3),
        ("raid6-v12", 4),
        ("raid10-v12", 4),
    ] {
        let mut array = native(profile, count, &[]);
        check_range(&mut array, 0, expected.len(), Some(&expected));
        for (offset, length) in [(17, 73), (4095, 8197), (18731, 63001)] {
            check_range(&mut array, offset, length, Some(&expected));
        }
        let end = array.reader.logical_size();
        check_range(&mut array, end - 17, 17, None);
        if profile == "linear-v12" {
            let boundary = array.members[&0].1.data_size_sectors * 512;
            let crossing = check_range(&mut array, boundary - 1, 2, None);
            assert_eq!(crossing.steps.len(), 2);
        }
    }
}

#[test]
fn native_missing_members_use_actual_replica_and_pq_helpers_for_unaligned_ranges() {
    let expected = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    for (profile, count, missing) in [
        ("raid1-v10", 2, vec![0]),
        ("raid10-v12", 4, vec![0, 2]),
        ("raid5-v11", 3, vec![0]),
        ("raid5-v090", 3, vec![1]),
        ("raid6-v12", 4, vec![0, 1]),
        ("raid6-v12", 4, vec![0, 2]),
    ] {
        let mut array = native(profile, count, &missing);
        let plan = check_range(&mut array, 0, expected.len(), Some(&expected));
        for step in &plan.steps {
            assert!(leaves(step)
                .iter()
                .all(|input| !missing.contains(&input.slot)));
            if let MdReadOperation::Parity {
                target: None,
                recovery,
            } = &step.operation
            {
                assert_eq!(recovery.missing_slots, missing);
                assert_eq!(
                    recovery.algorithm,
                    if profile.starts_with("raid6") {
                        MdRecoveryAlgorithm::Raid6Pq
                    } else {
                        MdRecoveryAlgorithm::Xor
                    }
                );
            }
        }
        for (offset, length) in [(0, 1), (17, 73), (4095, 8197), (18731, 63001)] {
            check_range(&mut array, offset, length, Some(&expected));
        }
    }
}

#[test]
fn native_plans_reject_overflow_outside_ranges_and_excessive_expansion_without_io() {
    let mut array = native("raid0-v12", 2, &[]);
    let size = array.reader.logical_size();
    assert!(matches!(
        array.reader.plan_range(size, 1),
        Err(MdReadPlanError::InvalidRange)
    ));
    assert!(matches!(
        array.reader.plan_range(size + 1, 0),
        Err(MdReadPlanError::InvalidRange)
    ));
    assert!(matches!(
        array.reader.plan_range(u64::MAX, 1),
        Err(MdReadPlanError::Overflow)
    ));
    assert!(array.reader.plan_range(size, 0).unwrap().steps.is_empty());
    assert!(matches!(
        array
            .reader
            .plan_range(0, (MAX_MD_READ_PLAN_STEPS as u64 + 1) * 4096),
        Err(MdReadPlanError::StepLimit { required, limit })
            if required == MAX_MD_READ_PLAN_STEPS + 1 && limit == MAX_MD_READ_PLAN_STEPS
    ));
    assert!(array.events.lock().unwrap().is_empty());
    check_range(
        &mut array,
        0,
        1,
        Some(&std::fs::read(fixtures().join("oracle.bin")).unwrap()),
    );
}

#[test]
fn native_parity_input_budget_accepts_the_boundary_and_rejects_the_next_step() {
    let array = native("raid6-v12", 4, &[]);
    let first = array.reader.plan_range(0, 1).unwrap();
    let inputs_per_step = leaves(&first.steps[0]).len();
    let steps = MAX_MD_READ_PLAN_INPUTS / inputs_per_step;
    let length = steps as u64 * first.chunk_bytes;
    let plan = array.reader.plan_range(0, length).unwrap();
    assert_eq!(plan.steps.len(), steps);
    assert_eq!(
        plan.steps
            .iter()
            .map(|step| leaves(step).len())
            .sum::<usize>(),
        steps * inputs_per_step
    );
    assert!(matches!(
        array.reader.plan_range(0, length + first.chunk_bytes),
        Err(MdReadPlanError::InputLimit { required, limit })
            if required == (steps + 1) * inputs_per_step && limit == MAX_MD_READ_PLAN_INPUTS
    ));
    assert!(array.events.lock().unwrap().is_empty());
}

#[test]
fn native_parity_plans_preserve_every_supported_missing_slot_combination() {
    let expected = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    for (profile, count, failures) in [
        ("raid5-v11", 3, 1),
        ("raid5-v090", 3, 1),
        ("raid6-v12", 4, 2),
    ] {
        let mut combinations = (0..count as u32).map(|slot| vec![slot]).collect::<Vec<_>>();
        if failures == 2 {
            for first in 0..count as u32 {
                for second in first + 1..count as u32 {
                    combinations.push(vec![first, second]);
                }
            }
        }
        for missing in combinations {
            let mut array = native(profile, count, &missing);
            let plan = check_range(&mut array, 0, expected.len(), Some(&expected));
            for step in &plan.steps {
                let MdReadOperation::Parity { target, recovery } = &step.operation else {
                    panic!("native parity must retain its recovery operation");
                };
                assert_eq!(recovery.missing_slots, missing);
                assert_eq!(recovery.helpers.len(), count - missing.len());
                let position = ((step.logical_start / plan.chunk_bytes)
                    % u64::from(recovery.parameters.data_disks))
                    as u32;
                if let Some(target) = target {
                    assert_eq!(target.slot, recovery.parameters.target_slot);
                    let helper = recovery
                        .helpers
                        .iter()
                        .find(|helper| helper.input.slot == target.slot)
                        .unwrap();
                    assert!(matches!(helper.role, MdHelperRole::Data {
                        position: actual_position, q_exponent,
                    } if actual_position == position && q_exponent == recovery.parameters.target_q_exponent));
                } else {
                    assert!(missing.contains(&recovery.parameters.target_slot));
                }
                for helper in &recovery.helpers {
                    match helper.role {
                        MdHelperRole::P => {
                            assert_eq!(helper.input.slot, recovery.parameters.p_slot)
                        }
                        MdHelperRole::Q => {
                            assert_eq!(Some(helper.input.slot), recovery.parameters.q_slot)
                        }
                        MdHelperRole::Data {
                            position,
                            q_exponent,
                        } => {
                            assert!(position < recovery.parameters.data_disks);
                            assert!(q_exponent < recovery.parameters.data_disks);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn replica_comparison_is_preserved_after_mapping_extraction() {
    for (profile, count) in [("raid1-v10", 2), ("raid10-v12", 4)] {
        let mut array = native(profile, count, &[]);
        let plan = array.reader.plan_range(0, 1).unwrap();
        let MdReadOperation::CompareReadableReplicas { copies, .. } = &plan.steps[0].operation
        else {
            panic!("native mirror plan must compare actual copies");
        };
        let selected = &copies[1];
        let bytes = raw_bytes(&array, selected);
        let path = &array.members[&selected.slot].0;
        let mut changed = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        changed
            .seek(SeekFrom::Start(selected.source_offset))
            .unwrap();
        std::io::Write::write_all(&mut changed, &[bytes[0] ^ 1]).unwrap();
        changed.sync_all().unwrap();
        assert_eq!(
            array.reader.read_exact(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn parity_direct_io_failure_retains_the_declared_native_recovery_branch() {
    let expected = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    for (profile, count) in [("raid5-v11", 3), ("raid6-v12", 4)] {
        let mut array = native(profile, count, &[]);
        let plan = array.reader.plan_range(0, 73).unwrap();
        let MdReadOperation::Parity {
            target: Some(target),
            recovery,
        } = &plan.steps[0].operation
        else {
            panic!("healthy native parity must declare its direct target");
        };
        let (path, metadata) = &array.members[&target.slot];
        let changed = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        changed.set_len(metadata.data_offset_sectors * 512).unwrap();
        changed.sync_all().unwrap();
        drop(changed);
        let mut actual = vec![0; 73];
        array.reader.read_exact(&mut actual).unwrap();
        assert_eq!(actual, expected[..73]);
        let events = array.events.lock().unwrap();
        assert!(!events.is_empty());
        for event in events.iter() {
            assert_ne!(event.slot, target.slot);
            assert!(recovery.helpers.iter().any(|helper| {
                helper.input.slot == event.slot
                    && helper.input.source_offset == event.offset
                    && helper.input.length == event.bytes.len() as u64
            }));
        }
    }
}

#[test]
fn native_parity_rejects_real_io_failures_beyond_its_recovery_capability() {
    for (profile, count) in [("raid5-v11", 3), ("raid6-v12", 4)] {
        let mut array = native(profile, count, &[]);
        let plan = array.reader.plan_range(0, 73).unwrap();
        let MdReadOperation::Parity { recovery, .. } = &plan.steps[0].operation else {
            panic!("native parity must retain its recovery operation");
        };
        let mut unavailable = vec![recovery.parameters.target_slot, recovery.parameters.p_slot];
        unavailable.extend(recovery.parameters.q_slot);
        unavailable.sort_unstable();
        unavailable.dedup();
        assert_eq!(unavailable.len(), count - 1);
        for slot in unavailable {
            let (path, metadata) = &array.members[&slot];
            let changed = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            changed.set_len(metadata.data_offset_sectors * 512).unwrap();
            changed.sync_all().unwrap();
        }
        assert_eq!(
            array.reader.read_exact(&mut [0; 73]).unwrap_err().kind(),
            std::io::ErrorKind::Other
        );
    }
}

#[test]
fn native_admission_still_rejects_missing_required_members_and_version_conflicts() {
    let array = native("raid0-v12", 2, &[]);
    let mut members = Vec::new();
    for (path, metadata) in array.members.values() {
        let mut metadata = metadata.clone();
        if members.len() == 1 {
            metadata.events = metadata.events.checked_add(1).unwrap();
        }
        members.push(MdRaidMember::new(
            metadata,
            Box::new(RawImageReader::open(path).unwrap()),
        ));
    }
    assert!(matches!(
        MdRaidReader::open(members),
        Err(MdRaidError::MetadataConflict(_))
    ));
    let (path, metadata) = &array.members[&0];
    assert!(matches!(
        MdRaidReader::open(vec![MdRaidMember::new(
            metadata.clone(),
            Box::new(RawImageReader::open(path).unwrap())
        )]),
        Err(MdRaidError::MemberCount { .. })
    ));
    for (profile, count, present) in [
        ("linear-v12", 2, 1),
        ("raid5-v11", 3, 1),
        ("raid6-v12", 4, 1),
    ] {
        let array = native(profile, count, &[]);
        let members = array
            .members
            .values()
            .take(present)
            .map(|(path, metadata)| {
                MdRaidMember::new(
                    metadata.clone(),
                    Box::new(RawImageReader::open(path).unwrap()),
                )
            })
            .collect();
        assert!(matches!(
            MdRaidReader::open(members),
            Err(MdRaidError::MemberCount { .. })
        ));
    }
    let array = native("raid10-v12", 4, &[]);
    let plan = array.reader.plan_range(0, 1).unwrap();
    let MdReadOperation::CompareReadableReplicas { copies, .. } = &plan.steps[0].operation else {
        panic!("native RAID10 must retain its replica mapping");
    };
    let members = array
        .members
        .iter()
        .filter(|(slot, _)| !copies.iter().any(|copy| copy.slot == **slot))
        .map(|(_, (path, metadata))| {
            MdRaidMember::new(
                metadata.clone(),
                Box::new(RawImageReader::open(path).unwrap()),
            )
        })
        .collect();
    assert!(matches!(
        MdRaidReader::open(members),
        Err(MdRaidError::MetadataConflict(_))
    ));
}

#[test]
fn native_metadata_admission_rejects_repeated_raid6_q_coefficients() {
    let array = native("raid6-v12", 4, &[]);
    let members = array
        .members
        .values()
        .map(|(path, metadata)| {
            let mut metadata = metadata.clone();
            metadata.raid_disks = 258;
            MdRaidMember::new(metadata, Box::new(RawImageReader::open(path).unwrap()))
        })
        .collect();
    assert!(matches!(
        MdRaidReader::open(members),
        Err(MdRaidError::UnsupportedState(_))
    ));
}
