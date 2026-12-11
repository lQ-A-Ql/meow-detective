use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::extraction::artifact_query::{
    count_artifacts_by_type, query_artifact_rows, status_from_total,
};
use crate::analysis_service::extraction::attr_mapping::{
    attachment_details_attr, header_attr, optional_bool_attr, optional_string_attr,
    optional_u64_attr, string_attr, string_vec_attr, u64_attr,
};
use crate::analysis_service::AnalysisQuerySource;
use chrono::Utc;
use domain::analysis_query::{EmailAccountDto, EmailExtractionSummaryDto, EmailMessageDto};

pub fn get_email_extraction_summary(
    conn: &dyn AnalysisQuerySource,
    offset: u64,
    limit: u32,
) -> Result<EmailExtractionSummaryDto, AnalysisServiceError> {
    let total = count_artifacts_by_type(conn, "EmailMessage")?;
    let rows = query_artifact_rows(conn, &["EmailMessage"], offset, limit)?;
    let account_rows = query_artifact_rows(conn, &["EmailAccount"], 0, 100)?;
    let messages = rows
        .into_iter()
        .map(|row| EmailMessageDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            sent_at: optional_string_attr(&row.attrs, "sentAt"),
            received_at: optional_string_attr(&row.attrs, "receivedAt"),
            from: string_attr(&row.attrs, "from"),
            to: string_vec_attr(&row.attrs, "to"),
            cc: string_vec_attr(&row.attrs, "cc"),
            bcc: string_vec_attr(&row.attrs, "bcc"),
            reply_to: optional_string_attr(&row.attrs, "replyTo"),
            return_path: optional_string_attr(&row.attrs, "returnPath"),
            subject: string_attr(&row.attrs, "subject"),
            message_id: string_attr(&row.attrs, "messageId"),
            in_reply_to: optional_string_attr(&row.attrs, "inReplyTo"),
            references: string_vec_attr(&row.attrs, "references"),
            attachments: string_vec_attr(&row.attrs, "attachments"),
            attachment_details: attachment_details_attr(&row.attrs, "attachmentDetails"),
            headers: header_attr(&row.attrs, "headers"),
            body_preview: string_attr(&row.attrs, "bodyPreview"),
            body_plain: optional_string_attr(&row.attrs, "bodyPlain"),
            body_html: optional_string_attr(&row.attrs, "bodyHtml"),
            x_mailer: optional_string_attr(&row.attrs, "xMailer"),
            mail_client: optional_string_attr(&row.attrs, "mailClient"),
            x_originating_ip: optional_string_attr(&row.attrs, "xOriginatingIp"),
            container_path: optional_string_attr(&row.attrs, "containerPath"),
            message_index: optional_u64_attr(&row.attrs, "messageIndex"),
            message_class: optional_string_attr(&row.attrs, "messageClass"),
            content_status: optional_string_attr(&row.attrs, "contentStatus"),
            attachment_count: u64_attr(&row.attrs, "attachmentCount"),
            is_deleted: optional_bool_attr(&row.attrs, "isDeleted"),
        })
        .collect::<Vec<_>>();
    let accounts = account_rows
        .into_iter()
        .map(|row| EmailAccountDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            account: optional_string_attr(&row.attrs, "account"),
            email: optional_string_attr(&row.attrs, "email"),
            incoming_server: optional_string_attr(&row.attrs, "incomingServer"),
            outgoing_server: optional_string_attr(&row.attrs, "outgoingServer"),
            incoming_port: optional_u64_attr(&row.attrs, "incomingPort")
                .and_then(|value| u16::try_from(value).ok()),
            outgoing_port: optional_u64_attr(&row.attrs, "outgoingPort")
                .and_then(|value| u16::try_from(value).ok()),
            incoming_ssl: optional_bool_attr(&row.attrs, "incomingSsl"),
            outgoing_ssl: optional_bool_attr(&row.attrs, "outgoingSsl"),
            password: optional_string_attr(&row.attrs, "password"),
            password_status: optional_string_attr(&row.attrs, "passwordStatus"),
            password_algorithm: optional_string_attr(&row.attrs, "passwordAlgorithm"),
            mail_client: string_attr(&row.attrs, "mailClient"),
        })
        .collect::<Vec<_>>();
    Ok(EmailExtractionSummaryDto {
        result: conn.result(),
        status: status_from_total(total),
        total,
        messages,
        accounts,
        generated_at: Utc::now().to_rfc3339(),
        warnings: Vec::new(),
    })
}
