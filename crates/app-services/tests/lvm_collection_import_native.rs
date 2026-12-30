use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::analysis as timeline_service;
use app_services::cases as case_service;
use app_services::search as content_index_service;
use app_services::search as search_service;
use evidence_access::file_service;
use persistence_source::control as source_db;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;
use persistence_sqlite::repositories::ProcessingPhaseState;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::repositories::StructureViewAttemptRepo;
use source_reconstruction::{cluster_service, storage};

#[path = "support/native_member_catalog.rs"]
mod native_member_catalog;
#[path = "support/native_source_processing.rs"]
mod native_source_processing;
#[path = "support/prepared_lvm_analysis.rs"]
mod prepared_lvm_analysis;
#[path = "support/registered_block_verification.rs"]
mod registered_block_verification;
#[path = "support/registered_native_mapping.rs"]
pub mod registered_native_mapping;
#[path = "support/source_header.rs"]
mod source_header;

#[test]
fn native_collection_publishes_independent_lvm_source_with_preview_and_lifecycle() {
    let workspace = tempfile::Builder::new()
        .prefix("lvm-source-")
        .tempdir_in(scratch_root())
        .unwrap();
    let input = workspace.path().join("images");
    std::fs::create_dir(&input).unwrap();
    let fixtures =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fixtures/public-small");
    for index in 0..2 {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixtures.join(format!("lvm-native/shared-ext4/pv-{index}.raw.gz")))
                    .unwrap(),
            ),
            &mut File::create(input.join(format!("pv-{index}.raw"))).unwrap(),
        )
        .unwrap();
    }
    let plan =
        cluster_service::plan_linux_evidence_set_import(&input, Some("native-shared".into()))
            .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = plan.prepare_shared_sources(&cancel).unwrap();
    let configs = plan
        .member_import_configs_from_plan(Arc::clone(&shared))
        .unwrap();
    let case = case_service::create_case(workspace.path(), "LVM logical source", None).unwrap();
    let mut connection = case.write_session().unwrap();
    cluster_service::register_linux_evidence_set_import(&*connection, &case.meta.id, &plan)
        .unwrap();
    cluster_service::write_linux_evidence_set_manifest(&case.case_root, &plan).unwrap();
    for config in configs.into_iter().rev() {
        let job = JobRepo::new(&*connection)
            .create(&case.meta.id.0, "native PV member")
            .unwrap();
        let (_, catalog) = native_member_catalog::build(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            config,
            &job,
            &cancel,
        );
        assert_eq!(catalog.counts.failed, 0);
    }
    cluster_service::validate_collection_publication(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &plan,
        &shared,
        &cancel,
    )
    .unwrap();
    assert_eq!(
        DataSourceRepo::new(&*connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        2
    );
    for source in DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
    {
        let source_conn =
            persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source.id)
                .unwrap();
        let native =
            persistence_source::runtime::open_source_read_only(&case.case_root, &source.id.0)
                .unwrap();
        let partitions = native
            .partition_list_by_source(
                &native.snapshot(),
                &source.id.0,
                None,
                persistence_source::store::ScanDirection::Forward,
                16,
            )
            .unwrap();
        assert!(partitions
            .records
            .iter()
            .all(|partition| { partition.filesystem.as_deref() != Some("Ext4") }));
        for partition in &partitions.records {
            assert!(FileRepo::new(&source_conn)
                .find_by_partition_and_path(
                    &source.id,
                    usize::try_from(partition.partition_index).unwrap(),
                    "evidence.bin",
                )
                .unwrap()
                .is_none());
        }
    }

    let native_plans =
        evidence_access::storage_pools::discover_volumes_from_collection(&shared, &cancel).unwrap();
    assert_eq!(native_plans.len(), 1);
    let native_inputs = DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .iter()
        .map(|source| {
            SourceRevisionRepo::new(&*connection)
                .current(&case.meta.id.0, &source.id.0)
                .unwrap()
                .0
        })
        .collect::<Vec<_>>();
    let logical = storage::materialize_lvm_volume_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &native_plans[0],
        &native_inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    let logical = &logical;
    assert_eq!(logical.kind, domain::DataSourceKind::LvmLogicalVolume);
    let mut emulation_reader = persistence_sqlite::CaseReadSession::open(&case.db_path()).unwrap();
    let error = match emulation_services::emulation_plan::EmulationService::new(
        &mut emulation_reader,
        &case.case_root,
        &case.meta.id,
    )
    .preflight(&logical.id)
    {
        Ok(_) => panic!("nonbootable LVM media must fail preflight"),
        Err(error) => error,
    };
    let emulation_services::emulation_plan::EmulationPlanError::Preflight(error) = error else {
        panic!("nonbootable LVM media must fail preflight");
    };
    assert!(matches!(
        error.as_ref(),
        emulation_services::emulation_plan::EmulationPlanError::Unsupported(reason)
            if reason == "no supported initramfs storage driver was found"
    ));
    let summary = structure_runtime::get_linux_evidence_set_summary(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &plan.import_set_id,
    )
    .unwrap();
    assert!(summary
        .derived_sources
        .iter()
        .any(|source| source.data_source_id == logical.id.0));
    let graph =
        app_services::graph::get_infrastructure_graph(&*connection, &case.case_root, &case.meta.id)
            .unwrap();
    assert!(graph
        .nodes
        .iter()
        .any(|node| node.id == format!("data-source:{}", logical.id.0)));
    assert_eq!(
        graph
            .nodes
            .iter()
            .filter(|node| node.kind == "lvm_physical_volume")
            .count(),
        2
    );
    assert_eq!(
        graph
            .nodes
            .iter()
            .filter(|node| node.kind == "volume_group")
            .count(),
        1
    );
    let volume = graph
        .nodes
        .iter()
        .filter(|node| node.kind == "logical_volume")
        .collect::<Vec<_>>();
    assert_eq!(volume.len(), 1);
    assert!(graph.edges.iter().any(|edge| {
        edge.source_id == volume[0].id
            && edge.target_id == format!("data-source:{}", logical.id.0)
            && edge.relation_kind == "materializes_as"
    }));
    assert!(graph
        .nodes
        .iter()
        .filter(|node| node.kind == "filesystem")
        .all(|node| !matches!(node.name.as_str(), "LVM" | "BitLocker")));
    if let Some(path) = std::env::var_os("FORENSICS_CLUSTER_GRAPH_OUTPUT") {
        std::fs::write(path, transport::infrastructure_graph::response(Ok(graph))).unwrap();
    }
    {
        let prepared = Arc::new(
            evidence_access::storage_pools::PreparedLvmFilesystem::open(
                &logical.source_path,
                &cancel,
            )
            .unwrap(),
        );
        let probe = prepared.probe().unwrap();
        let pool = source_kernel::resources::global_pool();
        let available = pool.limits().bytes - pool.snapshot().0.bytes;
        let _occupied = pool
            .try_acquire(
                source_kernel::resources::Resources {
                    bytes: available - 64 * 1024 * 1024,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let filesystem = prepared.filesystem(&probe.candidates[0]).unwrap();
        assert!(filesystem
            .list_children("/")
            .unwrap()
            .iter()
            .any(|entry| entry.name == "evidence.bin"));
        assert!(prepared.probe().is_ok());
        let expected = std::fs::read(fixtures.join("mdraid/oracle.bin")).unwrap();
        prepared_lvm_analysis::verify(
            &case.case_root,
            &case.meta.id,
            &logical.id,
            prepared.clone(),
            &expected,
        );
    }
    assert_eq!(
        DataSourceRepo::new(&*connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        3
    );
    let repeated = storage::materialize_lvm_volume_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &native_plans[0],
        &native_inputs,
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    assert_eq!(repeated.id, logical.id);
    storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id).unwrap();
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &logical.id)
            .unwrap();
    let native =
        persistence_source::runtime::open_source_read_only(&case.case_root, &logical.id.0).unwrap();
    let partitions = native
        .partition_list_by_source(
            &native.snapshot(),
            &logical.id.0,
            None,
            persistence_source::store::ScanDirection::Forward,
            16,
        )
        .unwrap();
    let ext4 = partitions
        .records
        .iter()
        .find(|partition| partition.filesystem.as_deref() == Some("Ext4"))
        .unwrap();
    let file = FileRepo::new(&source_conn)
        .find_by_partition_and_path(
            &logical.id,
            usize::try_from(ext4.partition_index).unwrap(),
            "evidence.bin",
        )
        .unwrap()
        .unwrap();
    let expected = std::fs::read(fixtures.join("mdraid/oracle.bin")).unwrap();
    let preview = source_header::read(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &logical.id,
        &file.id,
        1024,
    )
    .unwrap();
    assert_eq!(preview, expected[..1024]);
    let mut stream = file_service::open_file_content_by_id(&source_conn, &file.id).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut stream, &mut bytes).unwrap();
    assert_eq!(bytes, expected);
    drop(stream);

    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        storage::materialize_lvm_volume_with_guard(
            &mut connection,
            &case.case_root,
            &case.meta.id,
            &native_plans[0],
            &native_inputs,
            &cancelled,
            None,
            None
        ),
        Err(evidence_access::storage_pools::LvmPlanError::Cancelled)
    ));

    let catalog_phase = DataSourceProcessingPhaseRepo::new(&*connection)
        .find(&logical.id, ProcessingPhase::Catalog)
        .unwrap()
        .unwrap();
    assert_eq!(catalog_phase.state, ProcessingPhaseState::Ready);
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::PendingPhase,
    )
    .unwrap();
    let competing_claim = DataSourceProcessingPhaseRepo::new(&*connection)
        .claim(
            &logical.id,
            ProcessingPhase::Catalog,
            catalog_phase.version,
            &catalog_phase.input_fingerprint,
            "competing-owner",
        )
        .unwrap();
    assert!(matches!(competing_claim, ProcessingPhaseClaim::Acquired(_)));
    assert!(matches!(
        storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id),
        Err(evidence_access::storage_pools::LvmPlanError::Busy)
    ));
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::ExpiredLease,
    )
    .unwrap();
    assert_eq!(
        DataSourceProcessingPhaseRepo::new(&*connection)
            .recover_interrupted("test owner lease expired")
            .unwrap(),
        1
    );
    storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id).unwrap();

    let publication = CatalogPublicationRepo::new(&*connection)
        .find(&logical.id)
        .unwrap()
        .unwrap();
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::PreparedPublication,
    )
    .unwrap();
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::RunningExpiredPhase,
    )
    .unwrap();
    DataSourceRepo::new(&*connection)
        .update_import_state(&logical.id, "pending", None)
        .unwrap();
    storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id).unwrap();
    assert_eq!(
        CatalogPublicationRepo::new(&*connection)
            .find(&logical.id)
            .unwrap()
            .unwrap()
            .state,
        "published"
    );
    let recovered_attempt = StructureViewAttemptRepo::new(&*connection)
        .find(&case.meta.id.0, &logical.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(recovered_attempt.attempt_id, publication.attempt_id);

    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::MissingViewAttempt,
    )
    .unwrap();
    let mut tampered_attempt = recovered_attempt.clone();
    tampered_attempt.receipt = format!(
        "{}{}",
        if tampered_attempt.receipt.starts_with('0') {
            "1"
        } else {
            "0"
        },
        &tampered_attempt.receipt[1..]
    );
    StructureViewAttemptRepo::new(&*connection)
        .bind(&case.meta.id.0, &tampered_attempt)
        .unwrap();
    assert!(matches!(
        storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id),
        Err(evidence_access::storage_pools::LvmPlanError::InvalidPublication)
    ));
    persistence_sqlite::test_fixtures::apply_catalog_fault(
        &*connection,
        &logical.id.0,
        persistence_sqlite::test_fixtures::CatalogFault::MissingViewAttempt,
    )
    .unwrap();
    StructureViewAttemptRepo::new(&*connection)
        .bind(&case.meta.id.0, &recovered_attempt)
        .unwrap();
    storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id).unwrap();

    let version = StorageObjectRepo::new(&*connection)
        .version_for_source(&case.meta.id.0, &logical.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        version.acquisition_ids,
        SourceRevisionRepo::new(&*connection)
            .acquisition_ids(&version.parent_source_revisions)
            .unwrap()
    );
    let logical_revision = SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &logical.id.0)
        .unwrap()
        .0;
    registered_native_mapping::assert_lvm_mapping(
        &*connection,
        &version,
        &logical_revision,
        &logical.source_path,
    );
    let (receipt, stats) = registered_block_verification::verify_range(
        &*connection,
        &case.case_root,
        &logical_revision,
        domain::structure::ByteRange::new(0, 4096).unwrap(),
        false,
        domain::structure::StructureAttemptRef {
            attempt_id: "lvm-range-attempt".into(),
            owner: "lvm-range-test".into(),
        },
    );
    assert_eq!(stats.verified_bytes, 4096);
    assert_eq!(
        receipt.dependency_revisions.len(),
        version.parent_source_revisions.len() + 1
    );
    for parent in &version.parent_source_revisions {
        assert!(receipt.dependency_revisions.contains(parent));
    }

    native_source_processing::execute(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &logical.id,
        &Arc::new(AtomicBool::new(false)),
    );
    let processing =
        persistence_sqlite::repositories::DataSourceProcessingPhaseRepo::new(&*connection)
            .list_for_data_source(&logical.id)
            .unwrap();
    assert_eq!(processing.len(), 1);
    assert!(processing
        .iter()
        .all(|phase| phase.state == persistence_sqlite::repositories::ProcessingPhaseState::Ready));
    let content = app_services::tasks::plan(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        domain::evidence_task::EvidenceTaskRequest::ContentIndex(
            domain::evidence_task::ContentIndexRequest {
                source_revision: logical_revision.clone(),
            },
        ),
        None,
    )
    .unwrap();
    let index_summary = content_index_service::build(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &content.input,
        &cancel,
        &|_, _| {},
    )
    .unwrap();
    assert!(index_summary.complete);
    app_services::tasks::finish(
        &mut connection,
        &case.meta.id,
        &content.task.task_id,
        &content.input,
        &Ok(domain::evidence_task::EvidenceTaskResult::ContentIndex(
            index_summary,
        )),
    )
    .unwrap();
    drop(content);
    drop(emulation_reader);
    let search = search_service::search_files_for_case(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &domain::file_search::SearchFilesRequest {
            query: "evidence.bin".into(),
            match_path: true,
            entry_type: Default::default(),
            extensions: Vec::new(),
            data_source_ids: vec![logical.id.0.clone()],
            sort_key: Default::default(),
            sort_direction: Default::default(),
            offset: 0,
            limit: 100,
            cursor: None,
        },
    )
    .unwrap();
    assert!(search.total >= 1);
    assert!(search
        .items
        .iter()
        .all(|hit| hit.data_source_id == logical.id.0));

    app_services::import::rebuild_timeline(
        &timeline_runtime(),
        &case.meta.id,
        &case.case_root,
        Some(&logical.id.0),
    )
    .unwrap();
    let timeline = timeline_service::query_timeline_for_case(
        &*connection,
        &case.case_root,
        &case.meta.id,
        0,
        100,
    )
    .unwrap();
    assert!(timeline.total >= 1);
    assert!(timeline
        .items
        .iter()
        .all(|event| event.data_source_id.as_deref() == Some(logical.id.0.as_str())));
    storage::materialize_lvm_source_catalog(&mut connection, &case.case_root, &logical.id).unwrap();

    let old_inputs = SourceRevisionRepo::new(&*connection)
        .inputs(&case.meta.id.0, &logical.id.0)
        .unwrap();
    let descriptor_before_replacement = std::fs::read(&logical.source_path).unwrap();
    let changed_parent = DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .into_iter()
        .find(|source| source.id.0 == old_inputs[0].source_id)
        .unwrap();
    let mut changed = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&changed_parent.source_path)
        .unwrap();
    changed.seek(SeekFrom::End(-1)).unwrap();
    let mut byte = [0];
    changed.read_exact(&mut byte).unwrap();
    changed.seek(SeekFrom::End(-1)).unwrap();
    changed.write_all(&[byte[0] ^ 0x80]).unwrap();
    changed.sync_all().unwrap();
    drop(changed);
    let updated_shared = plan.prepare_shared_sources(&cancel).unwrap();
    let mut replacement_inputs = Vec::new();
    for input in &old_inputs {
        let parent = DataSourceRepo::new(&*connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .into_iter()
            .find(|source| source.id.0 == input.source_id)
            .unwrap();
        let content = updated_shared
            .source_content(&parent.source_path, &parent.kind)
            .unwrap();
        let (_, mut revision_content) = SourceRevisionRepo::new(&*connection)
            .current(&case.meta.id.0, &input.source_id)
            .unwrap();
        revision_content.logical_size = content.logical_size;
        revision_content.metadata_identity = Some(content.metadata_identity());
        let replacement_reference = SourceRevisionRepo::new(&*connection)
            .bind(&case.meta.id.0, &input.source_id, &revision_content, true)
            .unwrap();
        let mut control =
            persistence_source::SourceWriteSession::open_or_create(&case.case_root, &parent.id)
                .unwrap();
        evidence_access::source_runtime::persist_registered_content(
            &control,
            &replacement_reference,
            content,
        )
        .unwrap();
        let mut generation = analysis_core::analysis_service::stage_source_generation(
            &control,
            &parent.id.0,
            &cancel,
        )
        .unwrap();
        let mut publication = None;
        control
            .with_immediate_tx(|transaction| {
                publication = Some(generation.bind(transaction)?);
                Ok::<_, analysis_core::analysis_service::AnalysisServiceError>(())
            })
            .unwrap();
        drop(publication);
        generation.commit();
        replacement_inputs.push(replacement_reference);
    }
    assert!(SourceRevisionRepo::new(&*connection)
        .require_current_inputs(&case.meta.id.0, &logical.id.0)
        .is_err());
    assert!(
        evidence_access::structure_access::plan_registered_lvm_mapping(
            &*connection,
            &logical_revision,
            domain::structure::ByteRange::new(0, 4096).unwrap(),
            &cancel,
        )
        .is_err()
    );
    assert!(source_header::read(
        &*connection,
        &case.case_root,
        &case.meta.id,
        &logical.id,
        &file.id,
        1024
    )
    .is_err());
    let updated_plans =
        evidence_access::storage_pools::discover_volumes_from_collection(&updated_shared, &cancel)
            .unwrap();
    assert_eq!(updated_plans.len(), 1);
    let replacement = storage::materialize_lvm_volume_with_guard(
        &mut connection,
        &case.case_root,
        &case.meta.id,
        &updated_plans[0],
        &replacement_inputs,
        &cancel,
        None,
        None,
    )
    .unwrap();
    let replacement = &replacement;
    assert_ne!(logical.id, replacement.id);
    assert_ne!(logical.source_path, replacement.source_path);
    assert_eq!(
        std::fs::read(&logical.source_path).unwrap(),
        descriptor_before_replacement
    );
    assert_eq!(
        SourceRevisionRepo::new(&*connection)
            .inputs(&case.meta.id.0, &logical.id.0)
            .unwrap(),
        old_inputs
    );
    assert_eq!(
        SourceRevisionRepo::new(&*connection)
            .inputs(&case.meta.id.0, &replacement.id.0)
            .unwrap(),
        replacement_inputs
    );
    let old_version = StorageObjectRepo::new(&*connection)
        .version_for_source(&case.meta.id.0, &logical.id.0)
        .unwrap()
        .unwrap();
    let replacement_version = StorageObjectRepo::new(&*connection)
        .version_for_source(&case.meta.id.0, &replacement.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        old_version.storage_object_id,
        replacement_version.storage_object_id
    );
    assert_ne!(old_version.id, replacement_version.id);
    let versions = StorageObjectRepo::new(&*connection)
        .versions_for_object(&case.meta.id.0, &old_version.storage_object_id)
        .unwrap();
    let (observations, publications): (Vec<_>, Vec<_>) = versions.iter().partition(|item| {
        item.version_kind == domain::structure::StorageObjectVersionKind::NativeObservation
    });
    assert_eq!(observations.len(), 1, "{versions:?}");
    assert_eq!(
        observations[0].native_object_id,
        old_version.native_object_id
    );
    assert_eq!(publications.len(), 2);
    assert!(publications.contains(&&old_version));
    assert!(publications.contains(&&replacement_version));
    let (_, output_revision) = SourceRevisionRepo::new(&*connection)
        .current(&case.meta.id.0, &replacement.id.0)
        .unwrap();
    assert_eq!(
        output_revision.metadata_identity.as_deref(),
        Some(replacement_version.id.0.as_str())
    );

    let replacement_conn =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &replacement.id)
            .unwrap();
    let replacement_native =
        persistence_source::runtime::open_source_read_only(&case.case_root, &replacement.id.0)
            .unwrap();
    let replacement_partitions = replacement_native
        .partition_list_by_source(
            &replacement_native.snapshot(),
            &replacement.id.0,
            None,
            persistence_source::store::ScanDirection::Forward,
            16,
        )
        .unwrap();
    let replacement_ext4 = replacement_partitions
        .records
        .iter()
        .find(|partition| partition.filesystem.as_deref() == Some("Ext4"))
        .unwrap();
    let replacement_file = FileRepo::new(&replacement_conn)
        .find_by_partition_and_path(
            &replacement.id,
            usize::try_from(replacement_ext4.partition_index).unwrap(),
            "evidence.bin",
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        source_header::read(
            &*connection,
            &case.case_root,
            &case.meta.id,
            &replacement.id,
            &replacement_file.id,
            1024
        )
        .unwrap(),
        expected[..1024]
    );

    drop(native);
    drop(source_conn);
    drop(replacement_native);
    drop(replacement_conn);
    case_service::delete_data_source_in(&mut connection, &case.case_root, &logical.id.0).unwrap();
    assert!(!source_db::source_dir(&case.case_root, &logical.id).exists());
    assert!(SourceRevisionRepo::new(&*connection)
        .inputs(&case.meta.id.0, &logical.id.0)
        .is_err());
    case_service::delete_data_source_in(&mut connection, &case.case_root, &replacement.id.0)
        .unwrap();
    assert!(!source_db::source_dir(&case.case_root, &replacement.id).exists());
    assert_eq!(receipt.bytes_verified, 4096);
    assert_eq!(receipt.source_revision, logical_revision);
    for parent in &version.parent_source_revisions {
        assert!(receipt.dependency_revisions.contains(parent));
    }
    assert_eq!(
        DataSourceRepo::new(&*connection)
            .find_by_case(&case.meta.id)
            .unwrap()
            .len(),
        2
    );
    case_service::close_case_drain(&mut connection, &case.meta.id.0, 1000).unwrap();
    let case_root = case.case_root.clone();
    drop(connection);
    drop(case);
    drop(updated_shared);
    drop(shared);
    drop(plan);
    case_service::delete_case(&case_root).unwrap();
    assert!(!case_root.exists());
}

fn scratch_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces");
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn timeline_runtime() -> app_services::import::PostImportRuntime {
    app_services::import::PostImportRuntime::new(
        std::sync::Arc::new(source_kernel::task_runtime::TaskManager::new()),
        std::sync::Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
        None,
    )
}
