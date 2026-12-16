use app_services::capability_service;
use domain::capability::{
    CapabilityKind as CapabilityKindDto, CapabilityState as CapabilityStateDto,
};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
};

#[path = "support/fjall_projection.rs"]
mod projection_support;

struct Fixture {
    case: source_kernel::active_case::ActiveCase,
    source: DataSourceId,
    _root: tempfile::TempDir,
}

fn fixture(import_state: &str, platform: Option<&str>) -> Fixture {
    let parent =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-capabilities");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let case =
        app_services::case_service::create_case(root.path(), "Capability service", None).unwrap();
    let source = DataSourceId("capability-source".into());
    let data_source = DataSource {
        id: source.clone(),
        name: "Capability source".into(),
        kind: DataSourceKind::E01,
        source_path: root.path().join("source.E01"),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&source.0, platform, None);
    storage.import_state = import_state.into();
    case.with_write::<_, persistence_sqlite::DbError>(|conn| {
        DataSourceRepo::new(conn).insert_with_storage(&case.meta.id, &data_source, &storage)
    })
    .unwrap();
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source).unwrap();
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case.meta.id, &data_source)
        .unwrap();
    let fjall = persistence_source::runtime::open_source_for_build(&source_conn, &source).unwrap();
    let receipt = projection_support::mark_source_projection_complete(&fjall, &source.0);
    persistence_source::store::seal_source_generation_with_control(
        fjall.source_store(),
        &source.0,
        "capability-fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    Fixture {
        _root: root,
        case,
        source,
    }
}

fn derive(fixture: &Fixture) -> domain::capability::CapabilityMatrix {
    fixture
        .case
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            capability_service::derive_capability_matrix(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap()
}

fn state(fixture: &Fixture, kind: CapabilityKindDto) -> CapabilityStateDto {
    derive(fixture)
        .sources
        .into_iter()
        .find(|row| row.data_source_id == fixture.source.0 && row.capability == kind)
        .unwrap()
        .state
}

#[test]
fn derived_read_model_does_not_write_presentation_rows() {
    let fixture = fixture("ready", Some("windows"));
    assert_eq!(
        state(&fixture, CapabilityKindDto::Catalog),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Search),
        CapabilityStateDto::Pending
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Graph),
        CapabilityStateDto::Pending
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::PlatformFacts),
        CapabilityStateDto::Pending
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Pending
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Pending
    );
    let rows = fixture
        .case
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            SourceCapabilityRepo::new(conn).list_for_case(&fixture.case.meta.id.0)
        })
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn metadata_only_source_marks_artifacts_not_applicable() {
    let fixture = fixture("ready_metadata", Some("windows"));
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::NotApplicable
    );
}

#[test]
fn unknown_platform_does_not_complete_unexecuted_platform_processing() {
    let fixture = fixture("ready", None);
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::NotApplicable
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::PlatformFacts),
        CapabilityStateDto::Pending
    );
}

#[test]
fn confirmed_processing_states_remain_independent_of_catalog_and_timeline() {
    let fixture = fixture("ready", Some("windows"));
    fixture
        .case
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let repository = SourceCapabilityRepo::new(conn);
            for (capability, state) in [
                ("search", "failed"),
                ("graph", "partial"),
                ("platformFacts", "notApplicable"),
                ("timeline", "ready"),
                ("artifacts", "ready"),
            ] {
                repository.upsert(&SourceCapabilityRow {
                    case_id: fixture.case.meta.id.0.clone(),
                    data_source_id: fixture.source.0.clone(),
                    capability: capability.into(),
                    state: state.into(),
                    revision: 4,
                    progress_done: 3,
                    progress_total: Some(5),
                    phase: Some("done".into()),
                    detail: None,
                    error_code: None,
                    derived: 0,
                    result_source_revision: None,
                    result_attempt_id: None,
                    result_owner_id: None,
                    result_receipt_id: None,
                    result_sha256: None,
                    result_generation_name: None,
                    updated_at: chrono::Utc::now().to_rfc3339(),
                })?;
            }
            Ok(())
        })
        .unwrap();
    let matrix = derive(&fixture);
    for (kind, expected) in [
        (CapabilityKindDto::Search, CapabilityStateDto::Failed),
        (CapabilityKindDto::Graph, CapabilityStateDto::Partial),
        (CapabilityKindDto::Artifacts, CapabilityStateDto::Ready),
        (
            CapabilityKindDto::PlatformFacts,
            CapabilityStateDto::NotApplicable,
        ),
    ] {
        let row = matrix
            .sources
            .iter()
            .find(|row| row.capability == kind)
            .unwrap();
        assert_eq!(row.state, expected);
        assert_eq!(row.revision, 4);
        assert!(!row.derived);
        assert_eq!(row.progress.as_ref().unwrap().done, 3);
    }
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Ready
    );
}

#[test]
fn unavailable_source_storage_is_a_query_error() {
    let fixture = fixture("ready", Some("windows"));
    let source_database = persistence_source::control::paths::source_db_path(
        &fixture.case.case_root,
        &fixture.source,
    );
    std::fs::remove_file(source_database).unwrap();
    fixture
        .case
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            assert!(capability_service::derive_capability_matrix(
                connection,
                &fixture.case.case_root,
                &fixture.case.meta.id,
            )
            .is_err());
            Ok(())
        })
        .unwrap();
}
