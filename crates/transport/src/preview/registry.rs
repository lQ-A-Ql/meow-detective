use domain::evidence_io::BoundFilePreview;
use prost::Message;

use domain::registry_browser::{RegistryBrowserKey, RegistryOverlaySource};
use crate::{
    proto::meow::preview::registry::v1 as wire,
    CommandError,
};

pub fn response(result: Result<BoundFilePreview<RegistryBrowserKey>, CommandError>) -> Vec<u8> {
    use wire::registry_preview_response::Result;
    wire::RegistryPreviewResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::RegistryKey {
                    overlay_source: match value.value.overlay_source {
                        RegistryOverlaySource::Base => wire::OverlaySource::Base,
                        RegistryOverlaySource::Recovered => wire::OverlaySource::Recovered,
                        RegistryOverlaySource::Merged => wire::OverlaySource::Merged,
                    } as i32,
                    overlay_warning: value.value.overlay_warning,
                    path: value.value.path,
                    name: value.value.name,
                    cell_offset: value.value.cell_offset,
                    last_write_time: value.value.last_write_time,
                    subkey_count: value.value.subkey_count,
                    value_count: value.value.value_count,
                    values: value
                        .value
                        .values
                        .into_iter()
                        .map(|value| wire::RegistryValue {
                            name: value.name,
                            value_type: value.value_type,
                            decoded: value.decoded,
                            raw_hex: value.raw_hex,
                            cell_offset: value.cell_offset,
                        })
                        .collect(),
                    subkeys: value.value.subkeys,
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}
