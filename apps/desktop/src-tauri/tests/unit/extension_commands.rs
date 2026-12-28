#[cfg(not(feature = "mount"))]
#[test]
fn disabled_mount_commands_return_typed_errors_without_opening_a_case() {
    use crate::command_registry::*;
    for result in [
        mount_image(),
        mount_physical_image(),
        unmount_image(),
        get_mount_status(),
        list_mounts(),
    ] {
        assert_eq!(result.unwrap_err().code, "UNSUPPORTED");
    }
}

#[cfg(not(feature = "emulation"))]
#[test]
fn disabled_emulation_refuses_session_creation_and_queries() {
    use crate::command_registry::*;
    for result in [
        prepare_emulation(),
        launch_emulation(),
        list_emulation_sessions(),
    ] {
        assert_eq!(result.unwrap_err().code, "UNSUPPORTED");
    }
}

#[cfg(not(feature = "mcp"))]
#[test]
fn disabled_mcp_commands_return_typed_errors() {
    use crate::command_registry::*;
    for result in [
        get_mcp_host_status(),
        set_mcp_host_settings(),
        list_mcp_host_tools(),
        call_mcp_host_tool(),
    ] {
        assert_eq!(result.unwrap_err().code, "UNSUPPORTED");
    }
}
