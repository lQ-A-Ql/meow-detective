use super::{MetadataProjection, SearchProjectionMarker};
use domain::{DataSourceId, FileEntry};

#[path = "search_metadata_publication.rs"]
mod publication;

fn projection() -> (
    crate::tests::support::native_processing::Fixture,
    MetadataProjection,
) {
    let mut fixture = crate::tests::support::native_processing::Fixture::directory(
        domain::DataSourcePlatform::Windows,
    );
    fixture.write("report.txt", b"metadata");
    fixture.publish();
    let request = fixture.request(
        crate::native_processing_service::NativeProcessingKind::Search,
        crate::import_analysis::ImportAnalysisMode::MetadataOnly,
    );
    let projection = MetadataProjection::new(&request.scope, "revision-1".into()).unwrap();
    drop(request);
    (fixture, projection)
}

fn entry(source: &DataSourceId) -> FileEntry {
    serde_json::from_value(serde_json::json!({
        "id":"mft:1:42", "data_source_id":source.0, "path":"[P1]/report.txt", "name":"report.txt",
        "entry_type":"File", "size":42, "ext":"txt", "deleted":true, "hidden":true,
        "system":false, "encrypted":true, "modified_at":"2026-10-18T08:30:00+08:00"
    }))
    .unwrap()
}

#[test]
fn native_catalog_adapter_preserves_metadata() {
    let (fixture, projection) = projection();
    let actual = projection.entry(&entry(&fixture.source.id)).unwrap();
    assert_eq!(actual.file_id, "mft:1:42");
    assert!(actual.deleted && actual.encrypted && actual.hidden);
}

#[test]
fn foreign_source_and_replaced_revision_are_rejected() {
    let (fixture, projection) = projection();
    assert!(projection
        .validate(&fixture.source.id, "revision-2")
        .is_err());
    assert!(projection.validate(&fixture.source.id, "").is_err());
    let mut wrong = entry(&fixture.source.id);
    wrong.data_source_id = DataSourceId("other".into());
    assert!(projection.entry(&wrong).is_err());
}

#[test]
fn nullable_metadata_and_partition_identity_are_retained() {
    let (fixture, projection) = projection();
    let mut entry = entry(&fixture.source.id);
    entry.id.0 = "mft:2:42".into();
    entry.path = "[P2]/report".into();
    entry.name = "report".into();
    entry.entry_type = domain::EntryType::Directory;
    entry.size = None;
    entry.ext = None;
    entry.modified_at = None;
    let document = projection.entry(&entry).unwrap();
    assert_eq!(document.file_id, "mft:2:42");
    assert_eq!(document.path, "[P2]/report");
    assert_eq!(document.modified_at, None);
    assert_eq!(document.size, None);
    assert!(document.extension.is_empty());
}

#[test]
fn publication_rejects_a_replaced_input_revision_before_writing_a_marker() {
    let (mut fixture, _) = projection();
    let connection = persistence_source::SourceWriteSession::open_or_create(
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let request = fixture.request(
        crate::native_processing_service::NativeProcessingKind::Search,
        crate::import_analysis::ImportAnalysisMode::MetadataOnly,
    );
    let scope = request.scope.clone();
    drop(request);
    persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&connection)
        .write(
            persistence_source::repositories::source_meta_repo::SEARCH_INPUT_REVISION_KEY,
            "7",
        )
        .unwrap();
    assert!(super::publish_generation(
        &connection,
        &scope,
        &fixture.case_root.join("index"),
        "6",
        "generation",
        5,
    )
    .is_err());
    let store = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert!(store
        .search_projection_marker(&store.snapshot(), &fixture.source.id.0)
        .unwrap()
        .is_none());
}

#[test]
fn search_projection_marker_round_trips_generation_and_revision() {
    let (_fixture, projection) = projection();
    let marker = SearchProjectionMarker {
        catalog_generation: projection.catalog_generation().clone(),
        input_revision: "17".into(),
        generation: "generation-1".into(),
        schema_version: 5,
        index_path: "sources/source/index".into(),
    };
    let bytes = serde_json::to_vec(&marker).unwrap();
    let decoded: SearchProjectionMarker = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(decoded, marker);
}
