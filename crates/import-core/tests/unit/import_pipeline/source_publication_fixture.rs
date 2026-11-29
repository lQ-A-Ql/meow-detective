use super::*;
use domain::{structure::NativeObservation, DataSource, DataSourceKind, DataSourceProvenance};
use evidence_access::datasource_service::{ImageCollectionPlan, LvmDiscoverySource};
use evidence_access::source_runtime::SourceIdentity;
use persistence_source::fjall::{KeyspaceName, PersistMode, VersionedEnvelope};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo,
    storage_control_repo::StorageOperationRecord,
};
use sha2::{Digest, Sha256};
use std::{fs::File, path::PathBuf, sync::Arc};

pub(super) struct Fixture {
    pub root: tempfile::TempDir,
    pub connection: Connection,
    pub source_connection: Connection,
    pub publication: PreparedImportPublication,
    pub reference: SourceRevisionRef,
    pub runtime: SourceRuntime,
    pub native: Vec<NativeObservation>,
}

pub(super) fn fixture() -> Fixture {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/source-publication");
    std::fs::create_dir_all(&target).unwrap();
    let root = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(target)
        .unwrap();
    let native_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    let paths = (0..2)
        .map(|index| {
            let path = root.path().join(format!("pv-{index}.raw"));
            let compressed = File::open(native_root.join(format!("pv-{index}.raw.gz"))).unwrap();
            std::io::copy(
                &mut flate2::read::GzDecoder::new(compressed),
                &mut File::create(&path).unwrap(),
            )
            .unwrap();
            path
        })
        .collect::<Vec<_>>();
    let sources = paths
        .iter()
        .map(|path| LvmDiscoverySource::new(path, DataSourceKind::Raw))
        .collect::<Vec<_>>();
    let collection = ImageCollectionPlan::prepare(&sources, &AtomicBool::new(false)).unwrap();
    let native = collection
        .native_observations(&paths[1], &DataSourceKind::Raw)
        .unwrap()
        .to_vec();
    assert_eq!(native.len(), 2);
    let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    let case_id = CaseId(uuid::Uuid::new_v4().to_string());
    connection
        .execute(
            "INSERT INTO cases(id,name) VALUES(?1,'Native publication')",
            [&case_id.0],
        )
        .unwrap();
    let source_id = DataSourceId(uuid::Uuid::new_v4().to_string());
    let source = DataSource {
        id: source_id.clone(),
        name: "native-pv".into(),
        kind: DataSourceKind::Raw,
        source_path: paths[1].clone(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&connection)
        .insert(&case_id, &source)
        .unwrap();
    let factory = collection
        .verified_factory(&paths[1], &DataSourceKind::Raw, &AtomicBool::new(false))
        .unwrap();
    let content = collection
        .source_content(&paths[1], &DataSourceKind::Raw)
        .unwrap();
    let reference = SourceRevisionRepo::new(&connection)
        .bind(
            &case_id.0,
            &source_id.0,
            &SourceRevisionContent::captured(
                AcquisitionId("native-fixture".into()),
                factory.logical_size(),
                None,
                content.logical_sha256.clone(),
            ),
            true,
        )
        .unwrap();
    let source_connection =
        source_kernel::source_db::open_source_db(root.path(), &source_id).unwrap();
    DataSourceRepo::new(&source_connection)
        .upsert_source_local_metadata(&case_id, &source)
        .unwrap();
    let job_id = JobRepo::new(&connection)
        .create(&case_id.0, "Native publication")
        .unwrap();
    let store = persistence_source::detail::open_store_for_write(&source_connection)
        .unwrap()
        .unwrap();
    let native_bytes = serde_json::to_vec(&native).unwrap();
    let receipt = store
        .write_envelope(
            KeyspaceName::Meta,
            b"native-publication-input".to_vec(),
            &VersionedEnvelope::new(
                "native-publication-input",
                1,
                job_id.0.clone(),
                source_id.0.clone(),
                1,
                native_bytes,
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    let digest = hex::encode(receipt.batch_digest);
    persistence_source::fjall::seal_source_generation_with_control(
        &store,
        &source_id.0,
        &job_id.0,
        &digest,
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let generation = persistence_source::detail::generation_name(&source_connection).unwrap();
    let observations = prepare_source_observations(
        &source_connection,
        &ObservationPublication {
            case_id: &case_id,
            source: &reference,
            acquisition_id: "native-fixture",
            attempt_id: &job_id.0,
            generation: &generation,
            receipt: &digest,
        },
        &native,
    )
    .unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    StorageControlRepo::new(&connection)
        .insert_operation(&StorageOperationRecord {
            operation_id: format!("source-import:{}", job_id.0),
            case_id: case_id.0.clone(),
            source_id: Some(source_id.0.clone()),
            attempt_id: job_id.0.clone(),
            operation_kind: "source_import".into(),
            state: StorageOperationState::Running,
            input_digest: Some(hex::encode(Sha256::digest(
                &serde_json::to_vec(&native).unwrap(),
            ))),
            expected_batch_digest: None,
            created_at: now.clone(),
            updated_at: now,
            last_error_code: None,
        })
        .unwrap();
    let runtime = SourceRuntime::new(
        SourceIdentity {
            case_id: case_id.0.clone(),
            data_source_id: source_id.clone(),
            revision: reference.revision,
            source_kind: DataSourceKind::Raw,
            path: paths[1].clone(),
        },
        Arc::clone(&factory),
    );
    Fixture {
        root,
        connection,
        source_connection,
        reference,
        runtime,
        native,
        publication: PreparedImportPublication {
            case_id,
            source_id,
            job_id,
            catalog_content: None,
            observations: Some(observations),
            digest,
        },
    }
}

pub(super) fn assert_unpublished(connection: &Connection, reference: &SourceRevisionRef) {
    let count = persistence_sqlite::repositories::structure_observation_repo::StructureObservationRepo::new(connection)
        .count_published(reference).unwrap();
    assert_eq!(count, 0);
    for table in ["storage_objects", "storage_object_versions"] {
        let count: u64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }
    let operations = StorageControlRepo::new(connection)
        .list_open_operations(&reference.case_id)
        .unwrap();
    assert!(operations.iter().all(
        |operation| operation.state == StorageOperationState::Running
            && operation.expected_batch_digest.is_none()
    ));
}
