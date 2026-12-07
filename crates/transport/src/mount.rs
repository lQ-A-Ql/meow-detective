use domain::mount::{MountMode, MountState, MountStatus};
use prost::Message;

use crate::{proto::meow::mount::v1 as wire, CommandError};

pub fn status(value: MountStatus) -> wire::MountStatus {
    wire::MountStatus {
        target: Some(wire::MountTarget {
            mount_id: value.target.mount_id,
            data_source_id: value.target.data_source_id,
            partition_index: value.target.partition_index,
            filesystem: value.target.filesystem,
            mount_point: value.target.mount_point,
            read_only: value.target.read_only,
            mode: match value.target.mode {
                MountMode::LogicalPartition => wire::MountMode::LogicalPartition,
                MountMode::PhysicalDisk => wire::MountMode::PhysicalDisk,
            } as i32,
            physical_device_path: value.target.physical_device_path,
            target_address: value.target.target_address,
        }),
        state: match value.state {
            MountState::Preparing => wire::MountState::Preparing,
            MountState::Mounted => wire::MountState::Mounted,
            MountState::Unmounting => wire::MountState::Unmounting,
            MountState::Released => wire::MountState::Released,
            MountState::Failed => wire::MountState::Failed,
        } as i32,
        active_handle_count: value.active_handle_count,
        error: value.error,
    }
}

pub fn response(result: Result<MountStatus, CommandError>) -> Vec<u8> {
    use wire::mount_response::Result;
    wire::MountResponse {
        result: Some(match result {
            Ok(value) => Result::Value(status(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn list_response(result: Result<Vec<MountStatus>, CommandError>) -> Vec<u8> {
    use wire::list_mounts_response::Result;
    wire::ListMountsResponse {
        result: Some(match result {
            Ok(values) => Result::Value(wire::MountStatuses {
                items: values.into_iter().map(status).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn unmount_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::unmount_response::Result;
    wire::UnmountResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::Unmounted {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
