use super::{model, wire, CommandError};

message!(EmailExtractionSummaryDto => EmailExtractionSummary {
    result: receipt,
    status: status, total: direct, messages: list, accounts: list, generated_at: time, warnings: direct,
});
message!(EmailAccountDto => EmailAccount {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, account: direct, email: direct,
    incoming_server: direct, outgoing_server: direct, incoming_port: integer, outgoing_port: integer,
    incoming_ssl: direct, outgoing_ssl: direct, password: direct, password_status: direct,
    password_algorithm: direct, mail_client: direct,
});
message!(EmailAttachmentDto => EmailAttachment {
    file_name: direct, size: direct, mime_type: direct, content_id: direct,
});
message!(EmailHeaderDto => EmailHeader { name: direct, value: direct });
message!(EmailMessageDto => EmailMessage {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, sent_at: optional_time, received_at: optional_time,
    from: direct, to: direct, cc: direct, bcc: direct, reply_to: direct, return_path: direct, subject: direct,
    message_id: direct, in_reply_to: direct, references: direct, attachments: direct, attachment_details: list,
    headers: list, body_preview: direct, body_plain: direct, body_html: direct, x_mailer: direct,
    mail_client: direct, x_originating_ip: direct, container_path: direct, message_index: direct,
    message_class: direct, content_status: direct, attachment_count: direct, is_deleted: direct,
});
