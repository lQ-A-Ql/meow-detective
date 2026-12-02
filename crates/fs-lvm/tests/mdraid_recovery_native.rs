use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::PathBuf,
};

use evidence_core::{EvidenceReader, RawImageReader};
use fs_lvm::mdraid::{
    probe_superblock,
    read_plan::{
        MdHelperRole, MdReadOperation, MdReadPlanError, MdRecoveryAlgorithm, MdRecoveryPlan,
    },
    recovery::{
        recover_range, recover_range_with_selection, NativeRecoveryBranch, NativeRecoverySelection,
    },
    MdRaidMember, MdRaidReader,
};

struct Fixture {
    reader: MdRaidReader,
    members: BTreeMap<u32, PathBuf>,
    _workspace: tempfile::TempDir,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small/mdraid")
}

fn fixture(profile: &str, count: usize, missing: &[u32]) -> Fixture {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/mdraid-recovery");
    std::fs::create_dir_all(&parent).unwrap();
    let workspace = tempfile::tempdir_in(parent).unwrap();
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
            members.insert(slot, path);
            readers.push(MdRaidMember::new(metadata, Box::new(raw)));
        }
    }
    Fixture {
        reader: MdRaidReader::open(readers).unwrap(),
        members,
        _workspace: workspace,
    }
}

fn recovery(fixture: &Fixture) -> MdRecoveryPlan {
    let plan = fixture.reader.plan_range(17, 73).unwrap();
    assert_eq!(plan.steps.len(), 1);
    match plan.steps.into_iter().next().unwrap().operation {
        MdReadOperation::Parity { recovery, .. } => recovery,
        _ => panic!("native fixture must provide a parity step"),
    }
}

fn inputs(fixture: &Fixture, recovery: &MdRecoveryPlan) -> Vec<(u32, Option<Vec<u8>>)> {
    recovery
        .helpers
        .iter()
        .map(|helper| {
            let mut raw = RawImageReader::open(&fixture.members[&helper.input.slot]).unwrap();
            raw.seek(SeekFrom::Start(helper.input.source_offset))
                .unwrap();
            let mut bytes = vec![0; usize::try_from(helper.input.length).unwrap()];
            let bytes = match raw.read_exact(&mut bytes) {
                Ok(()) => Some(bytes),
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => None,
                Err(error) => panic!("native helper read failed: {error}"),
            };
            (helper.input.slot, bytes)
        })
        .collect()
}

fn truncate_helper(fixture: &Fixture, recovery: &MdRecoveryPlan, slot: u32) {
    let helper = recovery
        .helpers
        .iter()
        .find(|helper| helper.input.slot == slot)
        .unwrap();
    let changed = std::fs::OpenOptions::new()
        .write(true)
        .open(&fixture.members[&slot])
        .unwrap();
    changed.set_len(helper.input.source_offset).unwrap();
    changed.sync_all().unwrap();
}

fn assert_selection(
    fixture: &mut Fixture,
    recovery: &MdRecoveryPlan,
    branch: NativeRecoveryBranch,
    helper_slots: Vec<u32>,
) -> NativeRecoverySelection {
    let columns = inputs(fixture, recovery);
    let mut output = vec![0; 73];
    let selection = recover_range_with_selection(recovery, &columns, &mut output).unwrap();
    assert_eq!(
        selection,
        NativeRecoverySelection {
            branch,
            helper_slots,
        }
    );
    let oracle = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    assert_eq!(output, oracle[17..90]);
    let mut original_output = vec![0; 73];
    recover_range(recovery, &columns, &mut original_output).unwrap();
    assert_eq!(original_output, output);
    fixture.reader.seek(SeekFrom::Start(17)).unwrap();
    let mut reader_output = vec![0; 73];
    fixture.reader.read_exact(&mut reader_output).unwrap();
    assert_eq!(reader_output, output);
    for slot in &selection.helper_slots {
        assert!(columns
            .iter()
            .any(|(candidate, bytes)| candidate == slot && bytes.is_some()));
    }
    selection
}

fn data_slots(recovery: &MdRecoveryPlan, excluded: &[u32]) -> Vec<u32> {
    let mut slots = recovery
        .helpers
        .iter()
        .filter_map(|helper| match helper.role {
            MdHelperRole::Data { position, .. } if !excluded.contains(&helper.input.slot) => {
                Some((position, helper.input.slot))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    slots.sort_unstable();
    slots.into_iter().map(|(_, slot)| slot).collect()
}

#[test]
fn real_missing_members_recover_native_steps_against_the_kernel_oracle() {
    let oracle = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    for (profile, count, missing) in [
        ("raid5-v11", 3, vec![0]),
        ("raid5-v11", 3, vec![1]),
        ("raid5-v090", 3, vec![1]),
        ("raid6-v12", 4, vec![0]),
        ("raid6-v12", 4, vec![0, 1]),
        ("raid6-v12", 4, vec![0, 2]),
        ("raid6-v12", 4, vec![0, 3]),
    ] {
        let fixture = fixture(profile, count, &missing);
        let mut rebuilt = 0;
        for (start, length) in [(17, 73), (4095, 8197), (18731, 63001)] {
            let plan = fixture.reader.plan_range(start, length).unwrap();
            for step in plan.steps {
                let MdReadOperation::Parity { target, recovery } = step.operation else {
                    panic!("native fixture must provide parity steps");
                };
                let mut output = vec![0; step.length as usize];
                let mut columns = inputs(&fixture, &recovery);
                columns.reverse();
                recover_range(&recovery, &columns, &mut output).unwrap();
                let start = step.logical_start as usize;
                assert_eq!(
                    output,
                    oracle[start..start + step.length as usize],
                    "{profile}:{missing:?}:{start}"
                );
                let mut selected_output = vec![0; step.length as usize];
                let selection =
                    recover_range_with_selection(&recovery, &columns, &mut selected_output)
                        .unwrap();
                assert_eq!(selected_output, output);
                assert!(!selection.helper_slots.is_empty());
                for slot in selection.helper_slots {
                    assert!(!missing.contains(&slot));
                    assert!(columns
                        .iter()
                        .any(|(candidate, bytes)| *candidate == slot && bytes.is_some()));
                }
                rebuilt += usize::from(target.is_none());
            }
        }
        assert!(rebuilt > 0, "{profile}:{missing:?}");
    }
}

#[test]
fn successful_target_retry_is_retained_even_when_other_helpers_are_unavailable() {
    let oracle = std::fs::read(fixtures().join("oracle.bin")).unwrap();
    let fixture = fixture("raid6-v12", 4, &[]);
    let recovery = recovery(&fixture);
    let target = recovery.parameters.target_slot;
    let all_columns = inputs(&fixture, &recovery);
    assert!(all_columns.iter().all(|(_, bytes)| bytes.is_some()));
    let mut output = vec![0; 73];
    let selection = recover_range_with_selection(&recovery, &all_columns, &mut output).unwrap();
    assert_eq!(selection.branch, NativeRecoveryBranch::Direct);
    assert_eq!(selection.helper_slots, [target]);
    assert_eq!(output, oracle[17..90]);
    let columns = all_columns
        .into_iter()
        .filter(|(slot, _)| *slot == target)
        .collect::<Vec<_>>();
    assert_eq!(columns.len(), 1);
    recover_range(&recovery, &columns, &mut output).unwrap();
    assert_eq!(output, oracle[17..90]);
    let selection = recover_range_with_selection(&recovery, &columns, &mut output).unwrap();
    assert_eq!(selection.branch, NativeRecoveryBranch::Direct);
    assert_eq!(selection.helper_slots, [target]);
    assert_eq!(output, oracle[17..90]);
}

#[test]
fn real_raid6_p_selection_excludes_a_successfully_read_q_column() {
    let mut fixture = fixture("raid6-v12", 4, &[]);
    let recovery = recovery(&fixture);
    let target = recovery.parameters.target_slot;
    let q = recovery.parameters.q_slot.unwrap();
    truncate_helper(&fixture, &recovery, target);
    let columns = inputs(&fixture, &recovery);
    assert!(columns
        .iter()
        .any(|(slot, bytes)| *slot == q && bytes.is_some()));
    assert!(columns
        .iter()
        .any(|(slot, bytes)| *slot == target && bytes.is_none()));
    let mut expected = vec![recovery.parameters.p_slot];
    expected.extend(data_slots(&recovery, &[target]));
    let selection = assert_selection(
        &mut fixture,
        &recovery,
        NativeRecoveryBranch::Raid6P,
        expected,
    );
    assert!(!selection.helper_slots.contains(&q));
}

#[test]
fn real_raid6_q_selection_uses_q_after_the_p_column_becomes_unreadable() {
    let mut fixture = fixture("raid6-v12", 4, &[]);
    let recovery = recovery(&fixture);
    let target = recovery.parameters.target_slot;
    let p = recovery.parameters.p_slot;
    truncate_helper(&fixture, &recovery, target);
    truncate_helper(&fixture, &recovery, p);
    let mut expected = vec![recovery.parameters.q_slot.unwrap()];
    expected.extend(data_slots(&recovery, &[target]));
    let selection = assert_selection(
        &mut fixture,
        &recovery,
        NativeRecoveryBranch::Raid6Q,
        expected,
    );
    assert!(!selection.helper_slots.contains(&p));
}

#[test]
fn real_raid6_two_data_losses_select_both_native_parity_columns() {
    let mut fixture = fixture("raid6-v12", 4, &[]);
    let recovery = recovery(&fixture);
    let target = recovery.parameters.target_slot;
    let other = data_slots(&recovery, &[target]);
    assert_eq!(other.len(), 1);
    truncate_helper(&fixture, &recovery, target);
    truncate_helper(&fixture, &recovery, other[0]);
    assert_selection(
        &mut fixture,
        &recovery,
        NativeRecoveryBranch::Raid6Pq,
        vec![
            recovery.parameters.p_slot,
            recovery.parameters.q_slot.unwrap(),
        ],
    );
}

#[test]
fn real_raid5_selection_reports_the_xor_branch_and_its_actual_inputs() {
    for profile in ["raid5-v11", "raid5-v090"] {
        let mut fixture = fixture(profile, 3, &[]);
        let recovery = recovery(&fixture);
        let target = recovery.parameters.target_slot;
        truncate_helper(&fixture, &recovery, target);
        let mut expected = vec![recovery.parameters.p_slot];
        expected.extend(data_slots(&recovery, &[target]));
        assert_selection(&mut fixture, &recovery, NativeRecoveryBranch::Xor, expected);
    }
}

#[test]
fn real_helper_io_failures_cannot_be_accepted_as_reconstructed_bytes() {
    let fixture = fixture("raid6-v12", 4, &[0]);
    let recovery = recovery(&fixture);
    for helper in recovery
        .helpers
        .iter()
        .filter(|helper| matches!(helper.role, MdHelperRole::P | MdHelperRole::Q))
    {
        let changed = std::fs::OpenOptions::new()
            .write(true)
            .open(&fixture.members[&helper.input.slot])
            .unwrap();
        changed.set_len(helper.input.source_offset).unwrap();
        changed.sync_all().unwrap();
    }
    let columns = inputs(&fixture, &recovery);
    assert_eq!(
        columns.iter().filter(|(_, bytes)| bytes.is_none()).count(),
        2
    );
    assert!(recover_range(&recovery, &columns, &mut [0; 73]).is_err());
    let mut output = [0xa5; 73];
    let error = recover_range_with_selection(&recovery, &columns, &mut output).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(matches!(
        error.get_ref().unwrap().downcast_ref::<MdReadPlanError>(),
        Some(MdReadPlanError::InvalidMapping)
    ));
    assert_eq!(output, [0xa5; 73]);
}

#[test]
fn recovery_rejects_duplicate_unknown_and_undeclared_slots() {
    let fixture = fixture("raid6-v12", 4, &[0]);
    let recovery = recovery(&fixture);
    let original = inputs(&fixture, &recovery);
    let mut duplicate = original.clone();
    duplicate[1] = duplicate[0].clone();
    assert!(recover_range(&recovery, &duplicate, &mut [0; 73]).is_err());
    let mut unknown = original.clone();
    unknown[0].0 = recovery.parameters.raid_disks;
    assert!(recover_range(&recovery, &unknown, &mut [0; 73]).is_err());
    let mut undeclared = original;
    undeclared[0].0 = recovery.parameters.target_slot;
    assert!(recovery.missing_slots.contains(&undeclared[0].0));
    assert!(recover_range(&recovery, &undeclared, &mut [0; 73]).is_err());
}

#[test]
fn recovery_rejects_short_long_and_empty_buffers() {
    let fixture = fixture("raid5-v11", 3, &[0]);
    let recovery = recovery(&fixture);
    let original = inputs(&fixture, &recovery);
    for length in [0, 72, 74] {
        assert!(recover_range(&recovery, &original, &mut vec![0; length]).is_err());
    }
    for length in [0, 72, 74] {
        let mut changed = original.clone();
        changed[0].1.as_mut().unwrap().resize(length, 0);
        assert!(recover_range(&recovery, &changed, &mut [0; 73]).is_err());
    }
    let mut changed = recovery;
    changed.helpers[0].input.length = 72;
    assert!(recover_range(&changed, &original, &mut [0; 73]).is_err());
}

#[test]
fn recovery_rejects_algorithm_version_and_geometry_parameter_changes() {
    let fixture = fixture("raid6-v12", 4, &[0]);
    let original = recovery(&fixture);
    let columns = inputs(&fixture, &original);
    let mutations: &[fn(&mut MdRecoveryPlan)] = &[
        |value| value.algorithm_version += 1,
        |value| value.algorithm = MdRecoveryAlgorithm::Xor,
        |value| value.parameters.level = 1,
        |value| value.parameters.layout = u32::MAX,
        |value| value.parameters.raid_disks = 0,
        |value| value.parameters.raid_disks = 4097,
        |value| value.parameters.data_disks += 1,
        |value| value.parameters.chunk_bytes = 0,
        |value| value.parameters.chunk_bytes = 513,
        |value| value.parameters.within_chunk = value.parameters.chunk_bytes,
        |value| value.parameters.within_chunk = value.parameters.chunk_bytes - 1,
        |value| value.parameters.row = u64::MAX,
        |value| value.parameters.p_slot = value.parameters.target_slot,
        |value| value.parameters.q_slot = None,
        |value| value.parameters.q_slot = Some(value.parameters.p_slot),
        |value| value.parameters.target_slot = value.parameters.p_slot,
        |value| value.parameters.target_q_exponent += 1,
    ];
    for mutate in mutations {
        let mut changed = original.clone();
        mutate(&mut changed);
        assert!(recover_range(&changed, &columns, &mut [0; 73]).is_err());
    }
}

#[test]
fn recovery_rejects_helper_role_range_and_missing_slot_changes() {
    let fixture = fixture("raid6-v12", 4, &[0]);
    let original = recovery(&fixture);
    let columns = inputs(&fixture, &original);
    let mutations: &[fn(&mut MdRecoveryPlan)] = &[
        |value| value.helpers[1] = value.helpers[0].clone(),
        |value| value.helpers[0].input.source_offset = u64::MAX,
        |value| {
            value.helpers[0].role = MdHelperRole::Data {
                position: u32::MAX,
                q_exponent: 0,
            }
        },
        |value| value.missing_slots.push(value.missing_slots[0]),
        |value| value.missing_slots[0] = value.helpers[0].input.slot,
        |value| {
            value.helpers.remove(0);
        },
    ];
    for mutate in mutations {
        let mut changed = original.clone();
        mutate(&mut changed);
        assert!(recover_range(&changed, &columns, &mut [0; 73]).is_err());
    }
}
