use transport::events::{EventEnvelope, EventTopic};

pub trait ApplicationEventSink: Send + Sync {
    fn emit(&self, event: &EventEnvelope<serde_json::Value>) -> std::io::Result<()>;
}

pub fn publish_application_event(
    sink: Option<&dyn ApplicationEventSink>,
    topic: EventTopic,
    payload: serde_json::Value,
) -> std::io::Result<()> {
    if let Some(sink) = sink {
        sink.emit(&EventEnvelope {
            event_id: uuid::Uuid::new_v4().to_string(),
            topic,
            ts: chrono::Utc::now(),
            payload,
        })?;
    }
    Ok(())
}
