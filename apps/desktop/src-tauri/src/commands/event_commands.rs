use std::str::FromStr;

use prost::Message;
use tauri::{
    ipc::{JavaScriptChannelId, Request, Response},
    State, Webview,
};
use transport::{proto::meow::events::v1 as wire, rpc, CommandError};

use crate::events::streams::EventStreams;

#[tauri::command]
pub(crate) fn subscribe_events(
    webview: Webview,
    streams: State<'_, EventStreams>,
    request: Request<'_>,
) -> Response {
    let result =
        super::protobuf::decode::<wire::SubscribeEventsRequest>(&request).and_then(|input| {
            let channel =
                JavaScriptChannelId::from_str(&format!("__CHANNEL__:{}", input.channel_id))
                    .map_err(CommandError::invalid_input)?
                    .channel_on(webview.clone());
            streams
                .subscribe(webview.label(), channel)
                .map(|subscription_id| wire::EventSubscription { subscription_id })
        });
    use wire::subscribe_events_response::Result;
    Response::new(
        wire::SubscribeEventsResponse {
            result: Some(match result {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(rpc::error(error)),
            }),
        }
        .encode_to_vec(),
    )
}

#[tauri::command]
pub(crate) fn unsubscribe_events(
    webview: Webview,
    streams: State<'_, EventStreams>,
    request: Request<'_>,
) -> Response {
    let result = super::protobuf::decode::<wire::UnsubscribeEventsRequest>(&request)
        .map(|input| streams.unsubscribe(webview.label(), &input.subscription_id));
    use wire::unsubscribe_events_response::Result;
    Response::new(
        wire::UnsubscribeEventsResponse {
            result: Some(match result {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(rpc::error(error)),
            }),
        }
        .encode_to_vec(),
    )
}
