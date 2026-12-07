use super::*;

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
