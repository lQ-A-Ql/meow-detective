//! mbox container extraction.

use super::super::ExtractionOutcome;
use super::container::{append_message, container_name, insert_non_empty};
use crate::analysis_service::candidates::EvidenceCandidate;
use containers_pst::MboxMessage;
use serde_json::Value;

const MBOX_EXTRACTOR_ID: &str = "email.mbox";

pub(super) fn extract_mbox_candidate(
    candidate: &EvidenceCandidate,
    bytes: &[u8],
) -> ExtractionOutcome {
    let mut outcome = ExtractionOutcome::default();
    let path = container_name(&candidate.path);
    let parsed = containers_pst::mbox::visit_mbox(bytes, false, |record| {
        let msg = MboxMessage::from(record.message);
        let source = record.source;
        append_message(
            &mut outcome,
            candidate,
            MBOX_EXTRACTOR_ID,
            &msg,
            path,
            |attrs| {
                insert_non_empty(attrs, "replyTo", &msg.reply_to);
                insert_non_empty(attrs, "returnPath", &msg.return_path);
                insert_non_empty(attrs, "xMailer", &msg.x_mailer);
                insert_non_empty(attrs, "xOriginatingIp", &msg.x_originating_ip);
                attrs.insert("isDeleted".into(), Value::Null);
                attrs.insert(
                    "messageSourceOffset".into(),
                    source.source_range.start.into(),
                );
                attrs.insert(
                    "messageSourceLength".into(),
                    (source.source_range.end - source.source_range.start).into(),
                );
                attrs.insert("mboxVariant".into(), source.variant.to_string().into());
                attrs.insert("mboxVariantInferred".into(), source.variant_inferred.into());
                attrs.insert("mboxBodyUnescaped".into(), source.unescaped.into());
            },
        );
        Ok(())
    });
    if let Err(error) = parsed {
        return ExtractionOutcome {
            warnings: vec![format!("mbox parse error for {}: {error}", candidate.path)],
            ..Default::default()
        };
    }
    outcome
}
