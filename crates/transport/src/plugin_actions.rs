use prost::Message;

use crate::{
    proto::meow::plugins::actions::v1 as wire,
    CommandError,
};

pub fn request(value: wire::ListPluginActionsRequest) -> Result<String, CommandError> {
    if value.plugin_id.trim().is_empty() || value.plugin_id.len() > 256 {
        return Err(CommandError::invalid_input("pluginId is invalid"));
    }
    Ok(value.plugin_id)
}

fn descriptor(
    value: domain::analysis_query::PluginActionDescriptorDto,
) -> wire::PluginActionDescriptor {
    wire::PluginActionDescriptor {
        id: value.id,
        label: value.label,
        description: value.description,
        input_kind: value.input_kind,
    }
}

pub fn response(
    result: Result<Vec<domain::analysis_query::PluginActionDescriptorDto>, CommandError>,
) -> Vec<u8> {
    use wire::list_plugin_actions_response::Result;
    wire::ListPluginActionsResponse {
        result: Some(match result {
            Ok(values) => Result::Value(wire::PluginActions {
                actions: values.into_iter().map(descriptor).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
