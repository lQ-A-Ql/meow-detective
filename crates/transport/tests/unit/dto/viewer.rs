use super::*;

#[test]
fn test_viewer_handle_dto_serialization() {
    let dto = ViewerHandleDto {
        handle_id: "file:123".to_string(),
        size: 1024,
        mime: Some("text/plain".to_string()),
        preview_kind: None,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("handleId"));
    assert!(json.contains("file:123"));
    assert!(json.contains("1024"));
}

#[test]
fn viewer_range_round_trip_preserves_exact_bytes_and_position() {
    let response = ViewerRangeResponseDto {
        offset: 17,
        bytes_read: 3,
        eof: true,
        raw_bytes: vec![0, 128, 255],
    };
    let value = serde_json::to_value(&response).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "offset": 17, "bytesRead": 3, "eof": true, "rawBytes": [0, 128, 255],
        })
    );
    let decoded: ViewerRangeResponseDto = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.raw_bytes, response.raw_bytes);
    assert_eq!(decoded.offset, response.offset);
    assert_eq!(decoded.bytes_read, response.bytes_read);
    assert_eq!(decoded.eof, response.eof);
}

#[test]
fn test_viewer_handle_dto_no_mime() {
    let dto = ViewerHandleDto {
        handle_id: "file:123".to_string(),
        size: 1024,
        mime: None,
        preview_kind: None,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(!json.contains("mime"));
}

#[test]
fn test_text_preview_dto_serialization() {
    let dto = TextPreviewDto {
        content: "Hello World".to_string(),
        encoding: "UTF-8".to_string(),
        is_truncated: false,
        line_count: 1,
        is_binary: false,
        language: Some("plaintext".to_string()),
        hex_dump: None,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("Hello World"));
    assert!(json.contains("UTF-8"));
}

#[test]
fn test_image_preview_dto_serialization() {
    let dto = ImagePreviewDto {
        data_url: "data:image/png;base64,...".to_string(),
        mime_type: "image/png".to_string(),
        width: 1920,
        height: 1080,
        size: 1024000,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("data:image/png"));
    assert!(json.contains("1920"));
}

#[test]
fn test_media_url_dto_serialization() {
    let dto = MediaUrlDto {
        mode: MediaPreviewModeDto::Inline,
        url: Some("data:video/mp4;base64,AAAA".to_string()),
        handle_id: None,
        mime_type: "video/mp4".to_string(),
        size: 10240000,
        can_read_ranges: false,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("data:video/mp4"));
    assert!(json.contains("canReadRanges"));
    assert!(json.contains("\"mode\":\"inline\""));
}

#[test]
fn test_media_url_protocol_serialization() {
    let dto = MediaUrlDto {
        mode: MediaPreviewModeDto::Protocol,
        url: Some("evidence-media://handle/file%3Aabc".to_string()),
        handle_id: Some("file:abc".to_string()),
        mime_type: "video/mp4".to_string(),
        size: 10240000,
        can_read_ranges: true,
    };
    let json = serde_json::to_string(&dto).unwrap();

    assert!(json.contains("\"mode\":\"protocol\""));
    assert!(json.contains("evidence-media://handle/file%3Aabc"));
    assert!(json.contains("handleId"));
}

#[test]
fn test_viewer_range_request_deserialization() {
    let json = r#"{"handleId":"file:123","offset":0,"length":1024}"#;
    let dto: ViewerRangeRequestDto = serde_json::from_str(json).unwrap();
    assert_eq!(dto.handle_id, "file:123");
    assert_eq!(dto.offset, 0);
    assert_eq!(dto.length, 1024);
}

#[test]
fn viewer_range_request_clamps_oversized_length() {
    let mut dto = ViewerRangeRequestDto {
        handle_id: "file:123".to_string(),
        offset: 0,
        length: u32::MAX,
    };

    dto.validate().unwrap();

    assert_eq!(dto.length, MAX_VIEWER_RANGE_LENGTH);
}

#[test]
fn viewer_range_request_rejects_empty_handle() {
    let mut dto = ViewerRangeRequestDto {
        handle_id: " ".to_string(),
        offset: 0,
        length: 1024,
    };

    assert!(dto.validate().is_err());
}

#[test]
fn viewer_range_request_rejects_zero_length() {
    let mut dto = ViewerRangeRequestDto {
        handle_id: "file:123".to_string(),
        offset: 0,
        length: 0,
    };

    assert!(dto.validate().is_err());
}

#[test]
fn media_range_request_clamps_oversized_length() {
    let mut dto = MediaRangeRequestDto {
        handle_id: "file:123".to_string(),
        offset: 0,
        length: u32::MAX,
    };

    dto.validate().unwrap();

    assert_eq!(dto.length, MAX_VIEWER_RANGE_LENGTH);
}

#[test]
fn media_range_request_rejects_zero_length() {
    let mut dto = MediaRangeRequestDto {
        handle_id: "file:123".to_string(),
        offset: 0,
        length: 0,
    };

    assert!(dto.validate().is_err());
}

#[test]
fn test_document_preview_dto_serialization() {
    let dto = DocumentPreviewDto {
        kind: "sqlite".to_string(),
        summary: "2 tables".to_string(),
        sections: vec![DocumentSectionDto {
            title: "Table: logins".to_string(),
            lines: vec![
                "id | url | username".to_string(),
                "1 | http://a | admin".to_string(),
            ],
            table: Some(DocumentTableDto {
                columns: vec!["id".to_string(), "url".to_string(), "username".to_string()],
                rows: vec![vec![
                    "1".to_string(),
                    "http://a".to_string(),
                    "admin".to_string(),
                ]],
            }),
        }],
        truncated: true,
        warnings: vec![],
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["kind"], "sqlite");
    assert_eq!(json["summary"], "2 tables");
    assert_eq!(json["sections"][0]["title"], "Table: logins");
    assert_eq!(json["sections"][0]["table"]["columns"][0], "id");
    assert_eq!(json["sections"][0]["table"]["rows"][0][2], "admin");
    assert_eq!(json["truncated"], true);
    assert!(json.get("warnings").is_none());

    let round_trip: DocumentPreviewDto = serde_json::from_value(json).unwrap();
    let table = round_trip.sections[0].table.as_ref().unwrap();
    assert_eq!(table.columns.len(), 3);
    assert_eq!(table.rows.len(), 1);

    let empty = DocumentPreviewDto {
        kind: "pdf".to_string(),
        summary: String::new(),
        sections: Vec::new(),
        truncated: false,
        warnings: Vec::new(),
    };
    let json = serde_json::to_value(&empty).unwrap();
    assert_eq!(json["sections"].as_array().unwrap().len(), 0);

    let line_only = DocumentSectionDto {
        title: "Page 1".to_string(),
        lines: vec!["hello".to_string()],
        table: None,
    };
    let json = serde_json::to_value(&line_only).unwrap();
    assert!(json.get("table").is_none());
}
