use prost::Message;
use transport::proto::meow::{emulation::v1 as emulation, mount::v1 as mount};

#[test]
fn mount_binary_response_retains_integer_counts_and_mode() {
    let bytes = transport::mount::response(Ok(domain::mount::MountStatus {
        target: domain::mount::MountTarget {
            mount_id: "mount".into(),
            data_source_id: "source".into(),
            partition_index: u32::MAX,
            filesystem: "NTFS".into(),
            mount_point: "M:".into(),
            read_only: true,
            mode: domain::mount::MountMode::LogicalPartition,
            physical_device_path: None,
            target_address: None,
        },
        state: domain::mount::MountState::Mounted,
        active_handle_count: u64::MAX,
        error: None,
    }));
    let decoded = mount::MountResponse::decode(bytes.as_slice()).unwrap();
    let Some(mount::mount_response::Result::Value(status)) = decoded.result else {
        panic!("mount response value");
    };
    assert_eq!(status.active_handle_count, u64::MAX);
    assert_eq!(
        status.target.unwrap().mode,
        mount::MountMode::LogicalPartition as i32
    );
}

#[test]
fn emulation_repair_conversion_retains_u64_and_outcome_semantics() {
    let value = transport::emulation::repair(domain::emulation::EmulationFsRepairResult {
        session_id: "session".into(),
        data_source_id: "source".into(),
        items: vec![domain::emulation::EmulationFsRepairItem {
            partition_index: 1,
            initial_state: domain::emulation::EmulationFsVolumeState::Dirty,
            state: domain::emulation::EmulationFsVolumeState::Clean,
            repaired: true,
            log_bytes: u64::MAX,
        }],
    });
    let bytes = transport::emulation::repair_response(Ok(value));
    let decoded = emulation::FsRepairResponse::decode(bytes.as_slice()).unwrap();
    let Some(emulation::fs_repair_response::Result::Value(result)) = decoded.result else {
        panic!("repair response value");
    };
    assert_eq!(result.items[0].log_bytes, u64::MAX);
    assert_eq!(
        result.items[0].initial_state,
        emulation::FsVolumeState::Dirty as i32
    );
    assert_eq!(
        result.items[0].state,
        emulation::FsVolumeState::Clean as i32
    );
}

#[test]
fn emulation_action_and_error_branches_require_known_values() {
    for value in [0, -1, i32::MAX] {
        assert!(transport::emulation::action(value).is_err());
    }
    let bytes = transport::emulation::session_response(Err(transport::CommandError::conflict(
        "case changed",
    )));
    assert!(matches!(
        emulation::SessionResponse::decode(bytes.as_slice())
            .unwrap()
            .result,
        Some(emulation::session_response::Result::Error(_))
    ));
}
