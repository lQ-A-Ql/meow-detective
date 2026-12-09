use domain::evidence_io::{BoundFilePreview, ImagePreview, MediaPreview};
use domain::evidence_io::{DocumentPreview, TextPreview};
use prost::Message;

use crate::{proto::meow::preview::content::v1 as wire, CommandError};

fn encode<T: Message>(value: T) -> Vec<u8> {
    value.encode_to_vec()
}

pub fn text_response(result: Result<BoundFilePreview<TextPreview>, CommandError>) -> Vec<u8> {
    use wire::text_preview_response::Result;
    encode(wire::TextPreviewResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::TextPreview {
                    content: value.value.content,
                    encoding: value.value.encoding,
                    is_truncated: value.value.is_truncated,
                    line_count: u32::try_from(value.value.line_count).map_err(|_| {
                        CommandError::internal("preview line count exceeds its protocol range")
                    })?,
                    is_binary: value.value.is_binary,
                    language: value.value.language,
                    hex_dump: value.value.hex_dump,
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_typed_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(wire::TextPreview { ..value }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    })
}

pub fn image_response(result: Result<BoundFilePreview<ImagePreview>, CommandError>) -> Vec<u8> {
    use wire::image_preview_response::Result;
    encode(wire::ImagePreviewResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::ImagePreview {
                    data: value.value.data,
                    mime_type: value.value.mime_type,
                    width: value.value.width,
                    height: value.value.height,
                    size: value.value.size,
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_typed_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(wire::ImagePreview { ..value }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    })
}

pub fn document_response(
    result: Result<BoundFilePreview<DocumentPreview>, CommandError>,
) -> Vec<u8> {
    use wire::document_preview_response::Result;
    encode(wire::DocumentPreviewResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::DocumentPreview {
                    kind: value.value.kind,
                    summary: value.value.summary,
                    sections: value
                        .value
                        .sections
                        .into_iter()
                        .map(|section| wire::DocumentSection {
                            title: section.title,
                            lines: section.lines,
                            table: section.table.map(|table| wire::DocumentTable {
                                columns: table.columns,
                                rows: table
                                    .rows
                                    .into_iter()
                                    .map(|row| wire::DocumentRow { cells: row })
                                    .collect(),
                            }),
                        })
                        .collect(),
                    truncated: value.value.truncated,
                    warnings: value.value.warnings,
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_typed_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(wire::DocumentPreview { ..value }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    })
}

pub fn media_response(result: Result<BoundFilePreview<MediaPreview>, CommandError>) -> Vec<u8> {
    use wire::media_url_response::Result;
    encode(wire::MediaUrlResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::MediaUrl {
                    handle_id: value.value.handle_id,
                    mime_type: value.value.mime_type,
                    size: value.value.size,
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_typed_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(wire::MediaUrl { ..value }),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    })
}
