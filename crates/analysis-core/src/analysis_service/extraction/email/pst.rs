//! PST/OST container extraction.

use super::super::ExtractionOutcome;
use super::container::{append_message, container_name};
use super::shared::identify_mail_client;
use crate::analysis_service::candidates::EvidenceCandidate;
use crate::analysis_service::MAX_ANALYSIS_SOURCE_BYTES;
use containers_pst::PstMessage;

const PST_EXTRACTOR_ID: &str = "email.pst";
const OST_EXTRACTOR_ID: &str = "email.ost";

pub(super) fn extract_pst_candidate(
    candidate: &EvidenceCandidate,
    bytes: &[u8],
) -> ExtractionOutcome {
    let mut outcome = ExtractionOutcome::default();
    if let Some(warning) = pst_validation_warning(candidate, bytes) {
        outcome.warnings.push(warning);
        return outcome;
    }
    let is_ost = candidate.path.to_lowercase().ends_with(".ost");
    let extractor_id = if is_ost {
        OST_EXTRACTOR_ID
    } else {
        PST_EXTRACTOR_ID
    };
    let messages = read_pst_messages(bytes, &candidate.path, is_ost, &mut outcome);
    let path = container_name(&candidate.path);
    for msg in messages {
        let folder = folder_path(path, &msg.folder_path);
        append_message(
            &mut outcome,
            candidate,
            extractor_id,
            &msg,
            &folder,
            |attrs| {
                if let Some(client) = identify_mail_client(&msg.x_mailer, &candidate.path) {
                    attrs.insert("mailClient".into(), client.into());
                }
                attrs.insert("isDeleted".into(), is_deleted_folder_path(&folder).into());
            },
        );
    }
    outcome
}

fn pst_validation_warning(candidate: &EvidenceCandidate, bytes: &[u8]) -> Option<String> {
    if bytes.len() < 4 || &bytes[0..4] != b"!BDN" {
        return Some(format!(
            "PST/OST file {} does not have expected magic bytes",
            candidate.path
        ));
    }
    // PST/OST readers need the complete file. Skip files that exceed the
    // analysis byte budget to avoid loading multi-GB archives into memory.
    if candidate.size > MAX_ANALYSIS_SOURCE_BYTES as u64 {
        return Some(format!(
            "PST/OST file {} ({} bytes) exceeds analysis source byte limit ({}); skipped",
            candidate.path, candidate.size, MAX_ANALYSIS_SOURCE_BYTES
        ));
    }
    if is_pst_encrypted(bytes) {
        return Some(format!(
            "PST/OST file {} appears to be encrypted; skipping",
            candidate.path
        ));
    }
    None
}

fn read_pst_messages(
    bytes: &[u8],
    candidate_path: &str,
    is_ost: bool,
    outcome: &mut ExtractionOutcome,
) -> Vec<PstMessage> {
    let kind = if is_ost { "OST" } else { "PST" };
    match containers_pst::pst::PstReader::from_bytes(bytes.to_vec()) {
        Ok(reader) => match reader.read_messages() {
            Ok(messages) => messages,
            Err(err) => {
                outcome.warnings.push(format!(
                    "{kind} read_messages error for {candidate_path}: {err}"
                ));
                Vec::new()
            }
        },
        Err(err) => {
            outcome
                .warnings
                .push(format!("{kind} open error for {candidate_path}: {err}"));
            Vec::new()
        }
    }
}

fn folder_path(container_path: &str, message_folder_path: &str) -> String {
    if message_folder_path.is_empty() {
        container_path.to_string()
    } else {
        format!("{}/{}", container_path, message_folder_path)
    }
}

fn is_pst_encrypted(bytes: &[u8]) -> bool {
    // PST header offset 0x1CC (bCryptMethod) indicates encryption:
    // 0 = no encryption, 1 = compressible encryption, 2 = high encryption.
    const CRYPT_METHOD_OFFSET: usize = 0x1CC;
    if bytes.len() <= CRYPT_METHOD_OFFSET {
        return false;
    }
    let method = bytes[CRYPT_METHOD_OFFSET];
    method != 0
}

fn is_deleted_folder_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    const DELETED_FOLDERS: &[&str] = &[
        "deleted items",
        "已删除邮件",
        "trash",
        "junk",
        "spam",
        "deleted",
    ];
    DELETED_FOLDERS
        .iter()
        .any(|name| lower.split(['/', '\\']).any(|segment| segment == *name))
}
