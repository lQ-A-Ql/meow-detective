#[path = "support/file_search_case.rs"]
mod file_search_case;
#[path = "support/fjall_projection.rs"]
mod fjall_projection;

use app_services::search_service::publication;
use domain::{evidence_lineage::GenerationRef, DataSourceId};
use persistence_source::runtime::SearchProjectionMarker;
use persistence_source::runtime::SEARCH_PROJECTION_MARKER_SCHEMA_VERSION;
use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::VersionedEnvelope;

fn setup() -> file_search_case::SearchCase {
    let case = file_search_case::SearchCase::new();
    case.add_source("source", &[file_search_case::document(42)]);
    case
}

fn marker(case: &file_search_case::SearchCase) -> SearchProjectionMarker {
    let source =
        persistence_source::runtime::open_source_read_only(&case.active.case_root, "source")
            .unwrap();
    source
        .search_projection_marker(&source.snapshot(), "source")
        .unwrap()
        .unwrap()
}

fn write_marker(case: &file_search_case::SearchCase, marker: &SearchProjectionMarker) {
    write_envelope(
        case,
        VersionedEnvelope::from_serializable(
            "search_projection_generation",
            SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
            "search:source",
            "source",
            1,
            marker,
        )
        .unwrap(),
    );
}

fn write_envelope(case: &file_search_case::SearchCase, envelope: VersionedEnvelope) {
    let source =
        persistence_source::runtime::open_source_read_write(&case.active.case_root, "source")
            .unwrap();
    source
        .write_envelope(
            KeyspaceName::Meta,
            encode_key("search", &[KeyPart::Text("source".into())]).unwrap(),
            &envelope,
            PersistMode::SyncAll,
        )
        .unwrap();
}

#[test]
fn resolved_publication_keeps_catalog_identity_and_rejects_another_index_session() {
    let case = setup();
    let marker = marker(&case);
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let input = publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .unwrap();
            assert_eq!(input.catalog_generation(), &marker.catalog_generation);
            input
                .validate_index(&marker.generation, marker.schema_version)
                .unwrap();
            assert!(input
                .validate_index("another-index-generation", marker.schema_version)
                .is_err());
            assert!(input
                .validate_index(&marker.generation, marker.schema_version + 1)
                .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn equal_catalog_counts_do_not_accept_another_catalog_generation() {
    let case = setup();
    let mut marker = marker(&case);
    marker.catalog_generation = GenerationRef::new(
        marker.catalog_generation.source_revision().clone(),
        "different-immutable-catalog",
    )
    .unwrap();
    write_marker(&case, &marker);
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .is_none());
            Ok(())
        })
        .unwrap();
}

#[test]
fn retained_publication_detects_search_input_changes_without_catalog_count_changes() {
    let case = setup();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let input = publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .unwrap();
            let control = persistence_source::SourceWriteSession::open_or_create(
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap();
            persistence_source::repositories::SourceMetaRepo::new(&control)
                .bump_revision(persistence_source::repositories::SEARCH_INPUT_REVISION_KEY)
                .unwrap();
            assert!(input.validate().is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn current_marker_corruption_is_reported_by_the_publication_reader() {
    let case = setup();
    write_envelope(
        &case,
        VersionedEnvelope::new(
            "search_projection_generation",
            SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
            "search:source",
            "source",
            1,
            b"{".to_vec(),
        ),
    );
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn previous_marker_version_is_rejected_without_rewriting_the_stored_input() {
    let case = setup();
    let legacy = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        1,
        "search:source",
        "source",
        1,
        &marker(&case),
    )
    .unwrap();
    write_envelope(&case, legacy.clone());
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .is_none());
            let source = persistence_source::runtime::open_source_read_only(
                &case.active.case_root,
                "source",
            )
            .unwrap();
            let stored = source
                .read_envelope(
                    &source.snapshot(),
                    KeyspaceName::Meta,
                    &encode_key("search", &[KeyPart::Text("source".into())]).unwrap(),
                )
                .unwrap()
                .unwrap();
            assert_eq!(stored, legacy);
            Ok(())
        })
        .unwrap();
}
