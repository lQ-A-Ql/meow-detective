//! Project one decoded container message into the artifact and timeline views.
use super::super::ExtractionOutcome;
use super::shared::build_body_preview;
use crate::analysis_service::artifact_builders::{
    base_attrs, make_artifact, make_timeline_event, string_array_value, title_or_url,
};
use crate::analysis_service::candidates::EvidenceCandidate;
use containers_pst::ContainerMessage;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn container_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

pub(super) fn insert_non_empty(attrs: &mut BTreeMap<String, Value>, key: &str, value: &str) {
    if !value.is_empty() {
        attrs.insert(key.into(), value.into());
    }
}

pub(super) fn append_message(
    outcome: &mut ExtractionOutcome,
    candidate: &EvidenceCandidate,
    extractor_id: &str,
    msg: &ContainerMessage,
    container_path: &str,
    add_metadata: impl FnOnce(&mut BTreeMap<String, Value>),
) {
    let from = match (msg.sender_name.as_str(), msg.sender_email.as_str()) {
        (name, "") => name.to_owned(),
        ("", email) => email.to_owned(),
        (name, email) => format!("{name} <{email}>"),
    };
    let title = format!("Email: {}", title_or_url(&msg.subject, &candidate.path));
    let mut attrs = base_attrs(candidate);
    attrs.insert("from".into(), from.clone().into());
    attrs.insert("containerPath".into(), container_path.into());
    attrs.insert("to".into(), string_array_value(&msg.to));
    attrs.insert("cc".into(), string_array_value(&msg.cc));
    attrs.insert("bcc".into(), string_array_value(&msg.bcc));
    attrs.insert("subject".into(), msg.subject.clone().into());
    attrs.insert("messageId".into(), msg.message_id.clone().into());
    attrs.insert(
        "bodyPreview".into(),
        build_body_preview(&msg.body_plain).into(),
    );
    insert_non_empty(&mut attrs, "bodyPlain", &msg.body_plain);
    insert_non_empty(&mut attrs, "bodyHtml", &msg.body_html);
    insert_non_empty(&mut attrs, "inReplyTo", &msg.in_reply_to);
    insert_non_empty(&mut attrs, "messageClass", &msg.message_class);
    if !msg.references.is_empty() {
        attrs.insert("references".into(), string_array_value(&msg.references));
    }
    if let Some(time) = msg.sent_time {
        attrs.insert("sentAt".into(), time.to_rfc3339().into());
    }
    if let Some(time) = msg.received_time {
        attrs.insert("receivedAt".into(), time.to_rfc3339().into());
    }
    insert_container_parts(&mut attrs, msg);
    add_metadata(&mut attrs);
    if let Some(time) = msg.sent_time.or(msg.received_time) {
        outcome.timeline_events.push(make_timeline_event(
            &candidate.file_id,
            "EMAIL_SENT",
            time,
            title.clone(),
            from.clone(),
            attrs.clone(),
            extractor_id,
        ));
    }
    outcome.artifacts.push(make_artifact(
        "EmailMessage",
        title,
        from,
        candidate,
        extractor_id,
        attrs,
    ));
}

fn insert_container_parts(attrs: &mut BTreeMap<String, Value>, msg: &ContainerMessage) {
    let mut names = Vec::new();
    let mut details = Vec::with_capacity(msg.attachments.len());
    for attachment in &msg.attachments {
        if !attachment.name.is_empty() {
            names.push(Value::String(attachment.name.clone()));
        }
        details.push(json!({
            "fileName": attachment.name,
            "size": attachment.size,
            "mimeType": attachment.mime_type,
            "contentId": attachment.content_id,
        }));
    }
    attrs.insert("attachmentCount".into(), names.len().into());
    attrs.insert("attachments".into(), Value::Array(names));
    attrs.insert("attachmentDetails".into(), Value::Array(details));
    let headers = msg
        .headers
        .iter()
        .map(|(name, value)| json!({"name": name, "value": value}))
        .collect();
    attrs.insert("headers".into(), Value::Array(headers));
}
