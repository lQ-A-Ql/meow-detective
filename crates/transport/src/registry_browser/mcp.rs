use serde_json::Value;

pub fn request_schema(tool_name: &str) -> Option<Value> {
    let document = match tool_name {
        "forensics.browse_registry_key" => {
            include_str!("../../schema/meow/mcp/v1/files.BrowseRegistryKeyRequest.schema.json")
        }
        "forensics.open_registry_hive" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.OpenHiveRequest.schema.json"
        ),
        "forensics.resolve_registry_key" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.ResolveKeyRequest.schema.json"
        ),
        "forensics.list_registry_subkeys" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.ListSubkeysRequest.schema.json"
        ),
        "forensics.list_registry_values" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.ListValuesRequest.schema.json"
        ),
        "forensics.read_registry_value_range" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.ReadValueRangeRequest.schema.json"
        ),
        "forensics.close_registry_hive" => include_str!(
            "../../schema/meow/registry/browser/v1/browser.CloseHiveRequest.schema.json"
        ),
        _ => return None,
    };
    Some(crate::mcp_files::schema(document))
}
