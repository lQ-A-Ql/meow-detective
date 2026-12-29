use super::*;
use crate::FileSearchOptions;
use crate::SearchFileDocument;
use tempfile::tempdir;

#[test]
fn create_search_index_creates_directory() {
    let dir = tempdir().unwrap();
    let index_path = dir.path().join("test_index");
    let result = SearchIndex::create(&index_path);
    assert!(result.is_ok());
    assert!(index_path.exists());
}

#[test]
fn legacy_schema_is_detected_and_rejected_for_file_query_session() {
    let dir = tempdir().unwrap();
    let index_path = dir.path().join("legacy-schema");
    std::fs::create_dir_all(&index_path).unwrap();
    let mut schema = tantivy::schema::Schema::builder();
    schema.add_text_field("file_id", tantivy::schema::STRING | tantivy::schema::STORED);
    schema.add_text_field("path", tantivy::schema::TEXT | tantivy::schema::STORED);
    schema.add_text_field("content", tantivy::schema::TEXT | tantivy::schema::STORED);
    schema.add_text_field("name", tantivy::schema::TEXT | tantivy::schema::STORED);
    drop(tantivy::Index::create_in_dir(&index_path, schema.build()).unwrap());
    SearchIndexIdentity::create(&index_path).unwrap();

    let index = SearchIndex::open(&index_path).unwrap();

    assert!(matches!(
        index.file_query_session(&FileSearchOptions::default()),
        Err(IndexError::Schema(_))
    ));
}

#[test]
fn malformed_search_field_contracts_are_rejected() {
    use tantivy::schema::{INDEXED, STORED};

    let cases = [
        ("file-id-wrong-type", 0u8),
        ("file-id-not-stored", 1),
        ("file-id-not-indexed", 2),
        ("path-not-stored", 3),
        ("path-wrong-type", 4),
        ("content-not-indexed", 5),
        ("content-not-stored", 6),
        ("content-wrong-type", 7),
    ];

    for (name, defect) in cases {
        let dir = tempdir().unwrap();
        let index_path = dir.path().join(name);
        std::fs::create_dir_all(&index_path).unwrap();
        let mut schema = tantivy::schema::Schema::builder();
        if defect == 0 {
            schema.add_u64_field("file_id", INDEXED | STORED | tantivy::schema::FAST);
        } else {
            let mut options = tantivy::schema::STRING | tantivy::schema::FAST;
            if defect != 1 {
                options = options | STORED;
            }
            if defect == 2 {
                options = tantivy::schema::TextOptions::default() | STORED | tantivy::schema::FAST;
            }
            schema.add_text_field("file_id", options);
        }
        if defect == 4 {
            schema.add_u64_field("path", STORED);
        } else if defect == 3 {
            schema.add_text_field("path", tantivy::schema::TEXT);
        } else {
            schema.add_text_field("path", tantivy::schema::TEXT | STORED);
        }
        if defect == 7 {
            schema.add_u64_field("content", INDEXED | STORED);
        } else if defect == 5 {
            schema.add_text_field("content", STORED);
        } else if defect == 6 {
            schema.add_text_field("content", tantivy::schema::TEXT);
        } else {
            schema.add_text_field("content", tantivy::schema::TEXT | STORED);
        }
        schema.add_text_field("name", tantivy::schema::TEXT | STORED);
        drop(tantivy::Index::create_in_dir(&index_path, schema.build()).unwrap());
        SearchIndexIdentity::create(&index_path).unwrap();

        let index = SearchIndex::open(&index_path).unwrap();
        assert!(
            matches!(
                index.validate_file_search_schema(),
                Err(IndexError::Schema(_))
            ),
            "schema defect: {name}"
        );
    }
}

#[test]
fn metadata_search_preserves_overlapping_ngram_positions() {
    let dir = tempfile::tempdir().unwrap();
    let index = SearchIndex::create(dir.path()).unwrap();
    let mut writer = index.metadata_writer().unwrap();
    writer
        .add_documents(&[SearchFileDocument {
            file_id: "report".to_string(),
            path: "/Downloads/report.txt".to_string(),
            name: "report.txt".to_string(),
            extension: "txt".to_string(),
            entry_type: "file".to_string(),
            size: Some(0),
            modified_at: None,
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
        }])
        .unwrap();
    writer.commit().unwrap();

    let session = index
        .file_query_session(&FileSearchOptions {
            query: "report".to_string(),
            ..Default::default()
        })
        .unwrap();

    assert_eq!(session.rank_after(None, 10).unwrap().total_count, 1);
}

#[test]
fn index_without_generation_identity_is_rejected() {
    let dir = tempdir().unwrap();
    let index_path = dir.path().join("missing-generation");
    std::fs::create_dir_all(&index_path).unwrap();
    let mut schema = tantivy::schema::Schema::builder();
    schema.add_text_field(
        "file_id",
        tantivy::schema::STRING | tantivy::schema::STORED | tantivy::schema::FAST,
    );
    schema.add_text_field("path", tantivy::schema::TEXT | tantivy::schema::STORED);
    schema.add_text_field("content", tantivy::schema::TEXT | tantivy::schema::STORED);
    schema.add_text_field("name", tantivy::schema::TEXT | tantivy::schema::STORED);
    drop(tantivy::Index::create_in_dir(&index_path, schema.build()).unwrap());

    assert!(SearchIndex::open(&index_path).is_err());
}

#[test]
fn index_with_previous_schema_identity_is_rejected() {
    let dir = tempdir().unwrap();
    let index_path = dir.path().join("previous-schema");
    let index = SearchIndex::create(&index_path).unwrap();
    drop(index);

    let identity_path = index_path.join(".meow-search-generation.json");
    let mut identity: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&identity_path).unwrap()).unwrap();
    identity["schemaVersion"] = serde_json::json!(3);
    std::fs::write(&identity_path, serde_json::to_vec(&identity).unwrap()).unwrap();

    let error = SearchIndex::open(&index_path)
        .err()
        .expect("previous physical schema must require an index rebuild");
    assert!(error
        .to_string()
        .contains("unsupported search schema version"));
}
