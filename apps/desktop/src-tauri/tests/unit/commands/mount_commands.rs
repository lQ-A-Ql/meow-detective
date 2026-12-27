use super::finish_mount;
use domain::mount::{MountMode, MountState, MountStatus, MountTarget};
use std::cell::Cell;
use transport::CommandError;

fn status(mode: MountMode) -> MountStatus {
    MountStatus {
        target: MountTarget {
            mount_id: "test-mount".into(),
            data_source_id: "test-source".into(),
            partition_index: 0,
            filesystem: "raw".into(),
            mount_point: "test-point".into(),
            read_only: true,
            mode,
            physical_device_path: None,
            target_address: None,
        },
        state: MountState::Mounted,
        active_handle_count: 0,
        error: None,
    }
}

#[test]
fn mount_audit_success_preserves_status_without_unmounting() {
    let mounted = status(MountMode::LogicalPartition);
    let result = finish_mount(
        mounted.clone(),
        |pending| {
            assert_eq!(pending.target.mount_id, mounted.target.mount_id);
            assert!(pending.target.read_only);
            Ok(())
        },
        |_| -> Result<(), &'static str> { panic!("audited mount must stay active") },
    )
    .unwrap();
    assert_eq!(result.target.mount_id, mounted.target.mount_id);
    assert_eq!(result.target.mode, mounted.target.mode);
    assert_eq!(result.state, mounted.state);
}

#[test]
fn mount_audit_failure_rolls_back_once_without_replacing_original_error() {
    let audit_returned = Cell::new(false);
    let cleanup_count = Cell::new(0);
    let error = finish_mount(
        status(MountMode::PhysicalDisk),
        |_| {
            audit_returned.set(true);
            Err(CommandError::conflict("mount audit failed"))
        },
        |id| {
            assert!(audit_returned.get());
            assert_eq!(id, "test-mount");
            cleanup_count.set(cleanup_count.get() + 1);
            Err("host cleanup failed")
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("mount audit failed"));
    assert_eq!(cleanup_count.get(), 1);
}
