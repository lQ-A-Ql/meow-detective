use std::sync::{Arc, Mutex};

use prost::Message;
use tauri::ipc::{Channel, InvokeResponseBody};
use transport::{proto::meow::events::v1::EventFrame, CommandError};

#[derive(Clone, Default)]
pub(crate) struct EventStreams(Arc<Mutex<Option<Subscription>>>);

struct Subscription {
    id: String,
    window: String,
    channel: Channel<InvokeResponseBody>,
}

impl EventStreams {
    pub(crate) fn subscribe(
        &self,
        window: &str,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<String, CommandError> {
        if window != "main" {
            return Err(CommandError::invalid_input(
                "event subscriptions require the main window",
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        *self.0.lock().expect("event subscription lock") = Some(Subscription {
            id: id.clone(),
            window: window.into(),
            channel,
        });
        Ok(id)
    }

    pub(crate) fn unsubscribe(&self, window: &str, id: &str) -> bool {
        let mut active = self.0.lock().expect("event subscription lock");
        if active
            .as_ref()
            .is_some_and(|subscription| subscription.id == id && subscription.window == window)
        {
            active.take();
            return true;
        }
        false
    }

    pub(crate) fn send(&self, event: EventFrame) -> tauri::Result<()> {
        let subscription = self
            .0
            .lock()
            .expect("event subscription lock")
            .as_ref()
            .map(|value| {
                (
                    value.id.clone(),
                    value.window.clone(),
                    value.channel.clone(),
                )
            });
        let Some((id, window, channel)) = subscription else {
            return Ok(());
        };
        let result = channel.send(InvokeResponseBody::Raw(event.encode_to_vec()));
        if result.is_err() {
            self.unsubscribe(&window, &id);
        }
        result
    }

    pub(crate) fn close(&self) {
        self.0.lock().expect("event subscription lock").take();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/events/streams.rs"]
mod tests;
