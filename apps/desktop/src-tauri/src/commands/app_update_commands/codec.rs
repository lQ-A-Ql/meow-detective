use std::str::FromStr;

use prost::Message;
use tauri::{ipc::JavaScriptChannelId, Webview};
use transport::{proto::meow::application::update::v1 as wire, CommandError};

use crate::app_update::{UpdateInfo, UpdatePhase, UpdateProgress};

pub(super) fn info(result: Result<UpdateInfo, CommandError>) -> Vec<u8> {
    use wire::update_info_response::Result;
    wire::UpdateInfoResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::UpdateInfo {
                current_version: value.current_version,
                configured: value.configured,
                portable: value.portable,
                available: value.available.map(|release| wire::UpdateRelease {
                    version: release.version,
                    notes: release.notes,
                    schema_compatible: release.schema_compatible,
                }),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn installed(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::install_update_response::Result;
    wire::InstallUpdateResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::InstalledUpdate {}),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn progress_channel(webview: Webview, id: u32) -> impl Fn(UpdateProgress) + Send + Sync {
    let channel = JavaScriptChannelId::from_str(&format!("__CHANNEL__:{id}"))
        .expect("a numeric channel identifier is valid")
        .channel_on::<_, tauri::ipc::InvokeResponseBody>(webview);
    move |value| {
        let frame = progress(value);
        if let Err(error) = channel.send(tauri::ipc::InvokeResponseBody::Raw(frame.encode_to_vec()))
        {
            tracing::warn!(%error, "Failed to send application update progress");
        }
    }
}

fn progress(value: UpdateProgress) -> wire::UpdateProgress {
    wire::UpdateProgress {
        phase: match value.phase {
            UpdatePhase::Downloading => wire::UpdatePhase::Downloading,
            UpdatePhase::Verifying => wire::UpdatePhase::Verifying,
            UpdatePhase::Restarting => wire::UpdatePhase::Restarting,
        } as i32,
        downloaded_bytes: value.downloaded_bytes,
        total_bytes: value.total_bytes,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/app_update_proto.rs"]
mod tests;
