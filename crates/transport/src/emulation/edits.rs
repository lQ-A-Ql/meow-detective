use crate::proto::meow::emulation::v1 as wire;
use domain::emulation as model;

pub fn account(value: model::EmulationBypassAccount) -> wire::BypassAccount {
    wire::BypassAccount {
        rid: value.rid,
        username: value.username,
        disabled: value.disabled,
        locked_out: value.locked_out,
        has_password: value.has_password,
    }
}

pub fn linux_account(value: model::EmulationLinuxAccount) -> wire::LinuxAccount {
    wire::LinuxAccount {
        username: value.username,
        has_password: value.has_password,
        locked: value.locked,
    }
}

pub fn bypass(value: model::EmulationBypassResult) -> wire::BypassResult {
    wire::BypassResult {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        rid: value.rid,
        username: value.username,
        password_cleared: value.password_cleared,
        account_enabled: value.account_enabled,
        already_passwordless: value.already_passwordless,
    }
}

pub fn osdata(value: model::EmulationOsdataCleanup) -> wire::OsdataCleanupResult {
    wire::OsdataCleanupResult {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        edits_applied: value.edits_applied,
        state: match value.state {
            model::EmulationOsdataCleanupState::Removed => wire::OsdataCleanupState::Removed,
            model::EmulationOsdataCleanupState::Absent => wire::OsdataCleanupState::Absent,
            model::EmulationOsdataCleanupState::RefusedNonEmpty => {
                wire::OsdataCleanupState::RefusedNonEmpty
            }
        } as i32,
    }
}

fn method(value: model::EmulationLinuxBypassMethod) -> i32 {
    (match value {
        model::EmulationLinuxBypassMethod::HostInPlace => wire::LinuxBypassMethod::HostInPlace,
        model::EmulationLinuxBypassMethod::None => wire::LinuxBypassMethod::None,
    }) as i32
}

fn blocker(value: model::EmulationLinuxBypassBlocker) -> i32 {
    (match value {
        model::EmulationLinuxBypassBlocker::SharedExtents => {
            wire::LinuxBypassBlocker::SharedExtents
        }
        model::EmulationLinuxBypassBlocker::DirtyLog => wire::LinuxBypassBlocker::DirtyLog,
        model::EmulationLinuxBypassBlocker::EncryptedVolume => {
            wire::LinuxBypassBlocker::EncryptedVolume
        }
        model::EmulationLinuxBypassBlocker::UnsupportedLayout => {
            wire::LinuxBypassBlocker::UnsupportedLayout
        }
        model::EmulationLinuxBypassBlocker::AccountNotFound => {
            wire::LinuxBypassBlocker::AccountNotFound
        }
        model::EmulationLinuxBypassBlocker::HashSchemeUnknown => {
            wire::LinuxBypassBlocker::HashSchemeUnknown
        }
    }) as i32
}

pub fn linux_bypass(value: model::EmulationLinuxBypassResult) -> wire::LinuxBypassResult {
    wire::LinuxBypassResult {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        username: value.username,
        password_set: value.password_set,
        already_configured: value.already_configured,
        status: match value.status {
            model::EmulationLinuxBypassStatus::Applied => wire::LinuxBypassStatus::Applied,
            model::EmulationLinuxBypassStatus::Unavailable => wire::LinuxBypassStatus::Unavailable,
        } as i32,
        method: method(value.method),
        reason: value.reason.map(blocker),
    }
}

pub fn inspection(value: model::EmulationLinuxBypassInspection) -> wire::LinuxBypassInspection {
    wire::LinuxBypassInspection {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        filesystem: value.filesystem,
        volume_reflink_enabled: value.volume_reflink_enabled,
        target_inode_reflink: value.target_inode_reflink,
        log_clean: value.log_clean,
        recommended_method: method(value.recommended_method),
        blockers: value.blockers.into_iter().map(blocker).collect(),
    }
}

pub fn efi(value: model::EmulationEfiFallbackResult) -> wire::EfiFallbackResult {
    wire::EfiFallbackResult {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        esp_partition_index: value.esp_partition_index,
        files_written: value.files_written,
        already_present: value.already_present,
        strategy: value.strategy.map(|strategy| match strategy {
            model::EmulationEfiFallbackStrategy::Shim => wire::EfiFallbackStrategy::Shim as i32,
            model::EmulationEfiFallbackStrategy::Grub => wire::EfiFallbackStrategy::Grub as i32,
            model::EmulationEfiFallbackStrategy::SystemdBoot => {
                wire::EfiFallbackStrategy::SystemdBoot as i32
            }
        }),
    }
}

fn volume_state(value: model::EmulationFsVolumeState) -> i32 {
    (match value {
        model::EmulationFsVolumeState::Clean => wire::FsVolumeState::Clean,
        model::EmulationFsVolumeState::Dirty => wire::FsVolumeState::Dirty,
        model::EmulationFsVolumeState::Unsupported => wire::FsVolumeState::Unsupported,
    }) as i32
}

pub fn repair(value: model::EmulationFsRepairResult) -> wire::FsRepairResult {
    wire::FsRepairResult {
        session_id: value.session_id,
        data_source_id: value.data_source_id,
        items: value
            .items
            .into_iter()
            .map(|item| wire::FsRepairItem {
                partition_index: item.partition_index,
                initial_state: volume_state(item.initial_state),
                state: volume_state(item.state),
                repaired: item.repaired,
                log_bytes: item.log_bytes,
            })
            .collect(),
    }
}
