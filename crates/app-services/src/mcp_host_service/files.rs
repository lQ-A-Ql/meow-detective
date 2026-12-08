use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::Value;
use transport::{
    proto::meow::{mcp::v1 as file_wire, registry::browser::v1 as registry_wire},
    registry_browser as codec,
};

use super::{
    arguments::validate_arguments, McpFileExtractionRequest, McpHostQueryContext,
    McpHostServiceError,
};
use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    registry_browser_service::{RegistryBrowserContext, RegistryBrowserRegistry},
};
use evidence_access::file_service::{self, PreviewRuntimeRegistry};

pub struct McpHostFileQueryContext<'a> {
    pub query: McpHostQueryContext<'a>,
    pub preview_runtime: &'a Arc<PreviewRuntimeRegistry>,
    pub bitlocker_runtime: &'a Arc<BitLockerUnlockRegistry>,
    pub registry_browser: &'a RegistryBrowserRegistry,
    pub managed_destination: Option<&'a Path>,
}

pub fn execute_file_tool(
    context: McpHostFileQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.analyze_image_steg" => {
            validate_arguments(name, arguments)?;
            let file_id = super::arguments::required_string(arguments, "fileId")?;
            let report = file_service::image_steg_for_source_case_with_bitlocker(
                context.bitlocker_runtime,
                context.query.connection,
                context.query.case_root,
                &context.query.case_meta.id,
                file_id,
            )
            .map_err(|source| McpHostServiceError::FileRead {
                file_id: file_id.to_owned(),
                source,
            })?;
            Ok(transport::proto_json::to_value(
                "meow.preview.steg.v1.ImageSteg",
                &transport::preview::steg::report(report),
            )?)
        }
        "forensics.browse_registry_key"
        | "forensics.open_registry_hive"
        | "forensics.resolve_registry_key"
        | "forensics.list_registry_subkeys"
        | "forensics.list_registry_values"
        | "forensics.read_registry_value_range"
        | "forensics.close_registry_hive" => execute_registry_tool(&context, name, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn execute_registry_tool(
    context: &McpHostFileQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let registry_context = RegistryBrowserContext {
        case_conn: context.query.connection,
        case_root: context.query.case_root,
        case_id: &context.query.case_meta.id,
        bitlocker: context.bitlocker_runtime,
        preview: context.preview_runtime,
    };
    match name {
        "forensics.browse_registry_key" => browse_registry_key(context, arguments),
        "forensics.open_registry_hive" => open_registry_hive(context, &registry_context, arguments),
        "forensics.resolve_registry_key" => {
            let request: registry_wire::ResolveKeyRequest = transport::proto_json::from_value(
                "meow.registry.browser.v1.ResolveKeyRequest",
                arguments.clone(),
            )?;
            let request = case_request(codec::resolve_key(request), &context.query.case_meta.id.0)?;
            let result = crate::registry_browser_service::resolve_key(
                context.registry_browser,
                &registry_context,
                request,
            )
            .map_err(McpHostServiceError::Registry)?;
            Ok(transport::proto_json::to_value(
                "meow.registry.browser.v1.KeyMetadata",
                &codec::key_value(result),
            )?)
        }
        "forensics.list_registry_subkeys" => {
            let request: registry_wire::ListSubkeysRequest = transport::proto_json::from_value(
                "meow.registry.browser.v1.ListSubkeysRequest",
                arguments.clone(),
            )?;
            let request = case_request(codec::subkeys(request), &context.query.case_meta.id.0)?;
            let result = crate::registry_browser_service::list_subkeys(
                context.registry_browser,
                &registry_context,
                request,
                codec::sizing(),
            )
            .map_err(McpHostServiceError::Registry)?;
            Ok(transport::proto_json::to_value(
                "meow.registry.browser.v1.KeyPage",
                &codec::subkeys_value(result),
            )?)
        }
        "forensics.list_registry_values" => {
            let request: registry_wire::ListValuesRequest = transport::proto_json::from_value(
                "meow.registry.browser.v1.ListValuesRequest",
                arguments.clone(),
            )?;
            let request = case_request(codec::values(request), &context.query.case_meta.id.0)?;
            let result = crate::registry_browser_service::list_values(
                context.registry_browser,
                &registry_context,
                request,
                codec::sizing(),
            )
            .map_err(McpHostServiceError::Registry)?;
            Ok(transport::proto_json::to_value(
                "meow.registry.browser.v1.ValuePage",
                &codec::values_value(result),
            )?)
        }
        "forensics.read_registry_value_range" => {
            let request: registry_wire::ReadValueRangeRequest = transport::proto_json::from_value(
                "meow.registry.browser.v1.ReadValueRangeRequest",
                arguments.clone(),
            )?;
            let request = case_request(codec::range(request), &context.query.case_meta.id.0)?;
            let result = crate::registry_browser_service::read_value_range(
                context.registry_browser,
                &registry_context,
                request,
            )
            .map_err(McpHostServiceError::Registry)?;
            Ok(transport::proto_json::to_value(
                "meow.registry.browser.v1.ValueRange",
                &codec::range_value(result),
            )?)
        }
        "forensics.close_registry_hive" => close_registry_hive(context, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn close_registry_hive(
    context: &McpHostFileQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: registry_wire::CloseHiveRequest = transport::proto_json::from_value(
        "meow.registry.browser.v1.CloseHiveRequest",
        arguments.clone(),
    )?;
    let request = case_request(codec::close(request), &context.query.case_meta.id.0)?;
    crate::registry_browser_service::close_hive(
        context.registry_browser,
        &context.query.case_meta.id.0,
        request,
    )
    .map_err(McpHostServiceError::Registry)?;
    Ok(serde_json::json!({"closed":true}))
}

fn browse_registry_key(
    context: &McpHostFileQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: file_wire::BrowseRegistryKeyRequest = transport::proto_json::from_value(
        "meow.mcp.v1.BrowseRegistryKeyRequest",
        arguments.clone(),
    )?;
    let file_ref = transport::evidence_reference::file_from_proto(
        &request.file_ref.ok_or(McpHostServiceError::InvalidInput)?,
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let result = file_service::browse_registry_key_for_case(
        context.bitlocker_runtime,
        context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &file_ref,
        &request.key_path,
    )
    .map_err(|source| McpHostServiceError::FileRead {
        file_id: file_ref
            .local_id()
            .expect("file reference has a local ID")
            .to_owned(),
        source,
    })?;
    Ok(serde_json::to_value(result)?)
}

fn open_registry_hive(
    context: &McpHostFileQueryContext<'_>,
    registry_context: &RegistryBrowserContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: registry_wire::OpenHiveRequest = transport::proto_json::from_value(
        "meow.registry.browser.v1.OpenHiveRequest",
        arguments.clone(),
    )?;
    let request = case_request(codec::open_hive(request), &context.query.case_meta.id.0)?;
    let result = crate::registry_browser_service::open_hive(
        context.registry_browser,
        registry_context,
        request,
    )
    .map_err(McpHostServiceError::Registry)?;
    let response = codec::session_value(result).map_err(protocol_error)?;
    Ok(transport::proto_json::to_value(
        "meow.registry.browser.v1.HiveSession",
        &response,
    )?)
}

fn protocol_error(error: transport::CommandError) -> McpHostServiceError {
    McpHostServiceError::Invalid(error.message)
}

fn case_request<T>(
    request: Result<(String, T), transport::CommandError>,
    active_case: &str,
) -> Result<T, McpHostServiceError> {
    let (case_id, request) = request.map_err(protocol_error)?;
    if case_id != active_case {
        return Err(McpHostServiceError::Invalid("案件已经切换".into()));
    }
    Ok(request)
}

pub fn extract_file(
    context: &McpHostFileQueryContext<'_>,
    request: &McpFileExtractionRequest,
) -> Result<domain::file_catalog::FileExtractionResult, McpHostServiceError> {
    let (destination, destination_scope) = match context.managed_destination {
        Some(destination) => (
            destination.to_path_buf(),
            file_service::FileExtractionDestinationScope::CaseManaged,
        ),
        None => {
            let destination = request
                .destination_path
                .as_deref()
                .ok_or_else(|| McpHostServiceError::Invalid("缺少导出目标路径".into()))?;
            (
                PathBuf::from(destination),
                file_service::FileExtractionDestinationScope::External,
            )
        }
    };
    let mut progress = |_| {};
    let result = file_service::extract_file_for_case_with_audit(
        context.bitlocker_runtime,
        file_service::CaseFileExtractionRequest {
            case_conn: context.query.connection,
            case_root: context.query.case_root,
            case_id: &context.query.case_meta.id,
            file_ref: &request.file_ref,
            destination_path: &destination,
            overwrite: request.overwrite,
            destination_scope,
        },
        &mut progress,
    )
    .map_err(|error| McpHostServiceError::Extraction(error.message))?;
    Ok(result)
}
