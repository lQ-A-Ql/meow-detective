#![cfg(not(all(
    feature = "mount",
    feature = "emulation",
    feature = "mcp",
    feature = "android"
)))]

use crate::command_registry::*;
use prost::Message;
use tauri::ipc::{InvokeResponseBody, IpcResponse};
use transport::proto::meow::common::v1::ErrorCategory;

macro_rules! unsupported {
    ($response:ident, $result:ident, $($command:ident),+ $(,)?) => {
        $(
            let InvokeResponseBody::Raw(bytes) = $command().body().unwrap() else {
                panic!("expected a binary response from {}", stringify!($command));
            };
            let Some(wire::$result::Result::Error(error)) = wire::$response::decode(&*bytes).unwrap().result else {
                panic!("expected an error from {}", stringify!($command));
            };
            assert_eq!(error.code, "UNSUPPORTED");
            assert_eq!(error.category(), ErrorCategory::Unsupported);
        )+
    };
}

#[cfg(not(feature = "android"))]
#[test]
fn disabled_android_commands_preserve_the_binary_error_envelope() {
    use transport::proto::meow::analysis::v1 as wire;
    unsupported!(
        AndroidDeviceInfoResponse,
        android_device_info_response,
        get_android_device_info
    );
    unsupported!(
        AndroidPackageSummaryResponse,
        android_package_summary_response,
        get_android_package_summary
    );
}

#[cfg(not(feature = "mount"))]
#[test]
fn disabled_mount_commands_return_typed_errors_without_opening_a_case() {
    use transport::proto::meow::mount::v1 as wire;
    unsupported!(
        MountResponse,
        mount_response,
        mount_image,
        mount_physical_image,
        get_mount_status
    );
    unsupported!(UnmountResponse, unmount_response, unmount_image);
    unsupported!(ListMountsResponse, list_mounts_response, list_mounts);
}

#[cfg(not(feature = "emulation"))]
#[test]
fn disabled_emulation_refuses_session_creation_and_queries() {
    use transport::proto::meow::emulation::v1 as wire;
    unsupported!(
        SessionResponse,
        session_response,
        prepare_emulation,
        launch_emulation,
        get_emulation_status,
        release_emulation
    );
    unsupported!(
        ListSessionsResponse,
        list_sessions_response,
        list_emulation_sessions
    );
    unsupported!(
        PreflightResponse,
        preflight_response,
        get_emulation_preflight
    );
    unsupported!(
        BypassAccountsResponse,
        bypass_accounts_response,
        get_emulation_bypass_accounts
    );
    unsupported!(
        LinuxAccountsResponse,
        linux_accounts_response,
        get_emulation_linux_accounts
    );
    unsupported!(BypassResponse, bypass_response, apply_emulation_bypass);
    unsupported!(
        LinuxBypassResponse,
        linux_bypass_response,
        apply_emulation_linux_bypass
    );
    unsupported!(
        OsdataCleanupResponse,
        osdata_cleanup_response,
        cleanup_emulation_osdata
    );
    unsupported!(
        LinuxBypassInspectionResponse,
        linux_bypass_inspection_response,
        inspect_emulation_linux_bypass
    );
    unsupported!(
        EfiFallbackResponse,
        efi_fallback_response,
        install_emulation_efi_fallback
    );
    unsupported!(
        FsRepairResponse,
        fs_repair_response,
        repair_emulation_fs_journals
    );
}

#[cfg(not(feature = "mcp"))]
#[test]
fn disabled_mcp_commands_return_typed_errors() {
    use transport::proto::meow::mcp::v1 as wire;
    unsupported!(
        HostStatusResponse,
        host_status_response,
        get_mcp_host_status,
        set_mcp_host_settings
    );
    unsupported!(
        ListHostToolsResponse,
        list_host_tools_response,
        list_mcp_host_tools
    );
    unsupported!(
        CallHostToolResponse,
        call_host_tool_response,
        call_mcp_host_tool
    );
}
