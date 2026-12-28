//! Re-exports the command identifiers needed by the desktop registration macro.

// Keep a single command list and the same typed IPC error for unavailable extensions.
macro_rules! extension_commands {
    ($feature:literal, $module:ident, $codec:ident, $($name:ident => $encode:ident),+ $(,)?) => {
        #[cfg(feature = $feature)]
        pub(crate) use crate::commands::$module::{$($name),+};
        $(
            #[cfg(not(feature = $feature))]
            #[tauri::command]
            pub(crate) fn $name() -> tauri::ipc::Response {
                let error = transport::CommandError::unsupported(
                    "This feature is unavailable in this edition.",
                );
                tauri::ipc::Response::new(transport::$codec::$encode(Err(error)))
            }
        )+
    };
}

extension_commands!(
    "mount", mount_commands, mount,
    get_mount_status => response,
    list_mounts => list_response,
    mount_image => response,
    mount_physical_image => response,
    unmount_image => unmount_response,
);
extension_commands!(
    "emulation", emulation_commands, emulation,
    apply_emulation_bypass => bypass_response,
    apply_emulation_linux_bypass => linux_bypass_response,
    cleanup_emulation_osdata => osdata_response,
    get_emulation_bypass_accounts => accounts_response,
    get_emulation_linux_accounts => linux_accounts_response,
    get_emulation_preflight => preflight_response,
    get_emulation_status => session_response,
    inspect_emulation_linux_bypass => inspection_response,
    install_emulation_efi_fallback => efi_response,
    launch_emulation => session_response,
    list_emulation_sessions => list_response,
    prepare_emulation => session_response,
    release_emulation => session_response,
    repair_emulation_fs_journals => repair_response,
);
extension_commands!(
    "mcp", mcp_commands, mcp_management,
    call_mcp_host_tool => call_response,
    get_mcp_host_status => status_response,
    list_mcp_host_tools => tools_response,
    set_mcp_host_settings => status_response,
);

extension_commands!(
    "android", analysis_commands, analysis,
    get_android_device_info => android_device,
    get_android_package_summary => android_packages,
);

pub(crate) use crate::commands::{
    analysis_commands::{
        get_browser_history_summary, get_case_overview_snapshot, get_email_extraction_summary,
        get_evidence_classification_summary, get_evtx_event_summary, get_file_classification_board,
        get_kubernetes_cluster_summary, get_linux_artifact_summary, get_linux_evidence_events,
        get_linux_evidence_set_summary, get_plugin_family_entries, get_registry_extraction_summary,
        get_registry_structured_summary, get_system_info, list_linux_evidence_sets,
        list_plugin_modules, run_plugin_extraction,
    },
    app_update_commands::{check_app_update, get_app_update_info, install_app_update},
    application_log_commands::{
        get_application_log, read_application_logs, reopen_application_log_writer,
    },
    artifact_commands::{
        get_artifact_by_id, get_artifact_families, get_artifact_family_counts,
        get_artifact_rows_request,
    },
    bitlocker_commands::{
        cancel_bitlocker_dictionary_attack, forget_persisted_bitlocker_key,
        get_bitlocker_dictionary_attack_status, import_unlocked_bitlocker_catalog,
        inspect_bitlocker_volume, lock_bitlocker_volume, restore_persisted_bitlocker_key,
        start_bitlocker_dictionary_attack, unlock_bitlocker_with_memory_image,
        unlock_bitlocker_with_password, unlock_bitlocker_with_recovery_password,
    },
    capability_commands::{
        cancel_source_capability, get_source_capabilities, retry_source_capability,
    },
    carving_commands::{
        export_carved_artifact, read_carved_artifact_range, search_carved_artifacts,
    },
    case_commands::{
        close_case, create_case, delete_case, delete_data_source, get_case_metrics,
        get_current_case, get_data_sources, get_recent_cases, get_recent_objects, open_case,
        remove_case_from_list, rename_data_source,
    },
    deleted_recovery_commands::{
        export_deleted_recovery, list_deleted_recoveries, read_deleted_recovery_range,
        run_deleted_recovery, search_deleted_recoveries_by_hash,
    },
    digest_commands::{calculate_evidence_digest, list_evidence_digests},
    disk_commands::list_local_disks,
    event_commands::{subscribe_events, unsubscribe_events},
    evidence_lineage_query::get_evidence_lineage,
    evidence_task_commands::{
        cancel_evidence_task, get_content_index_coverage, get_evidence_task, start_evidence_task,
    },
    file_commands::{
        analyze_image_steg, close_file_handle, extract_file, get_document_preview,
        get_file_children_request, get_file_jump_context, get_file_metadata, get_file_rows_request,
        get_file_tree_request, get_image_metadata, get_image_preview, get_media_url,
        get_text_preview, inspect_ntfs_file, open_file_handle_request, read_file_range,
    },
    graph_commands::{
        get_graph_snapshot, get_node_neighborhood, get_provenance_chain, list_graph_nodes,
        query_graph,
    },
    hex_search_commands::{cancel_hex_search, get_hex_search_status, start_hex_search},
    import::pipeline::import_data_source,
    infrastructure_commands::{get_infrastructure_graph, get_storage_range_plan},
    job_commands::get_jobs_snapshot,
    plugin_action_commands::list_plugin_actions,
    registry_browser_commands::{
        close_registry_hive, list_registry_hives, list_registry_subkeys, list_registry_values,
        locate_registry_search_hit, open_registry_hive, read_registry_value_range,
        resolve_registry_key, search_registry_hive,
    },
    report_commands::{export_report, get_report_history, save_report},
    search_commands::search_files_request,
    settings_commands::{get_app_settings, save_app_settings},
    storage_recovery_commands::{get_storage_recovery_report, repair_storage_operation},
    structure_run_control::{
        cancel_structure_run, plan_structure_run, retry_structure_run, start_structure_run,
    },
    structure_run_queries::{
        get_structure_receipt, get_structure_run, get_structure_run_input,
        list_structure_activities, list_structure_run_events, list_structure_targets,
    },
    timeline_commands::{
        get_timeline_event_by_id, get_timeline_events, get_timeline_facets,
        get_timeline_projection_status, rebuild_timeline_projection,
    },
};
