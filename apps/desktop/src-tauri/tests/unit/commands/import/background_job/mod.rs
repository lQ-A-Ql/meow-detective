use std::collections::HashSet;
mod cpu_budget;
mod phase_evidence;
mod raid_private;
mod rbd_prepared_private;
mod retained_members;
mod runtime_evidence;
mod shared_plan;
use std::fmt::Write;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant, SystemTime};

use app_services::import::StructureRunCapabilityPort;
use ceph_reconstruction::ceph_reconstruction::{
    discover_rbd_images_from_case_storage, open_rbd_head_image, RadosReplicaSource,
    SourceDbRadosObjectProvider,
};
use domain::evidence_io::FileRangeRequest;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchEntryType, SearchFilesRequest, SearchSortKey},
};
use domain::{
    structure::{RunOwner, RunState},
    CaseId, CaseMeta, DataSource, DataSourceId, EntryType, FileEntryId,
};
use evidence_access::datasource_service::{self, ImageFilesystemKind, PartitionStatus};
use import_core::processing::ImportAnalysisMode;
use persistence_source::control::{self as source_db, GlobalFileId};
use persistence_source::repositories::latest_state_set_sha256;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::CephBluefsReplayRepo;
use persistence_source::repositories::CephBluefsRepo;
use persistence_source::repositories::CephOsdRepo;
use persistence_source::repositories::CephRocksdbLatestStateRepo;
use persistence_source::repositories::CephRocksdbRepo;
use persistence_source::repositories::CephRocksdbSstRepo;
use persistence_source::repositories::CephRocksdbWalRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_source::repositories::BLUESTORE_SEMANTIC_DECODE_PROFILE;
use persistence_source::repositories::BLUESTORE_SEMANTIC_SCHEMA_VERSION;
use persistence_source::{SourceReadAccess, SourceReadSession, SourceWriteSession};
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::CephRbdLineageRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ImportBatchRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession, CaseWriteSession};
use source_reconstruction::derived_source_service::verify_derived_source_catalog;
use source_reconstruction::import_batch::{plan_image_batch, ImageBatchPlan};
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;
use tempfile::TempDir;

const PVE_CLUSTER_ROOT_ENV: &str = "FORENSICS_PVE_CLUSTER_ROOT";
const PVE_CASE_OUTPUT_ROOT_ENV: &str = "FORENSICS_PVE_CASE_OUTPUT_ROOT";
const PVE_RBD_CASE_ROOT_ENV: &str = "FORENSICS_PVE_RBD_CASE_ROOT";
const PVE_RBD_DEEP_PARENT_HASH_ENV: &str = "FORENSICS_PVE_RBD_DEEP_PARENT_HASH";
const PVE_RBD_COLD_ARTIFACT_REPLAY_ENV: &str = "FORENSICS_PVE_RBD_COLD_ARTIFACT_REPLAY";
const PVE_RBD_CATALOG_REBUILD_ENV: &str = "FORENSICS_PVE_RBD_CATALOG_REBUILD";
const PVE_MEMBER_COUNT: usize = 6;
const PVE_HOST_COUNT: usize = 3;
const PVE_CLUSTER_FSID: &str = "3f28d8bb-e754-475b-b471-b9c97161bbf7";
const PVE_RBD_IMAGE_ID: &str = "16ecc87af5c9";
const PVE_RBD_IMAGE_NAME: &str = "vm-100-disk-0";
const PVE_RBD_POOL_ID: i64 = 2;
const PVE_RBD_REPLICA_COUNT: usize = 3;
// The XFS parser began retaining valid non-ASCII and punctuation-only names
// instead of applying an evidence-losing ASCII whitelist. The retained PVE
// sample therefore grew by 427 real entries without changing its directories.
const PVE_RBD_RECORD_COUNT: u64 = 114_687;
const PVE_RBD_DIRECTORY_COUNT: u64 = 15_749;
const PVE_RBD_FILE_COUNT: u64 = 98_938;
const PVE_RBD_TOTAL_FILE_SIZE: u64 = 5_547_356_419;
const PVE_MEMBER_RELATIVE_PATHS: [&str; PVE_MEMBER_COUNT] = [
    "server01/server01-disk01.E01",
    "server01/server01-disk02.E01",
    "server02/server02-disk01.E01",
    "server02/server02-disk02.E01",
    "server03/server03-disk01.E01",
    "server03/server03-disk02.E01",
];
const PVE_OS_FILES: &[&str] = &[
    "/etc/passwd",
    "/etc/os-release",
    "/etc/hostname",
    "/var/lib/pve-cluster/config.db",
];

struct BluestoreSourceSummary {
    osd_uuid: String,
    osd_id: Option<u32>,
    ceph_fsid: Option<String>,
    bluefs_uuid: String,
}

struct BluestoreOracle {
    osd_id: u32,
    osd_uuid: &'static str,
    selected_epoch: i64,
    ceph_fsid: &'static str,
    bluefs_uuid: &'static str,
    crc32c: u32,
    extent_offset: u64,
    final_sequence: u64,
    file_count: usize,
    manifest_path: &'static str,
    wal_path: &'static str,
    rocksdb_identity: &'static str,
    manifest_file_number: u64,
    manifest_file_size: u64,
    rocksdb_live_sst_count: usize,
    rocksdb_next_file_number: u64,
    rocksdb_last_sequence: u64,
    rocksdb_log_number: u64,
    rocksdb_sst_data_block_count: u64,
    rocksdb_sst_entry_count: u64,
    rocksdb_wal_number: u64,
    rocksdb_wal_file_size: u64,
    rocksdb_wal_record_count: u32,
    rocksdb_wal_empty_batch_count: u32,
    rocksdb_wal_mutation_count: u64,
    rocksdb_wal_payload_bytes: u64,
    rocksdb_wal_first_sequence: u64,
    rocksdb_wal_last_sequence: u64,
    rocksdb_latest_state_sha256: &'static str,
    semantic: BluestoreSemanticOracle,
    representative_sst: Option<RepresentativeSstOracle>,
}

struct BluestoreSemanticOracle {
    semantic_sha256: &'static str,
    collection_count: u64,
    object_count: u64,
    blob_count: u64,
    onode_shard_count: u64,
    logical_extent_count: u64,
    physical_extent_count: u64,
    checksum_chunk_count: u64,
    shared_blob_count: u64,
    shared_ref_extent_count: u64,
}

struct RepresentativeSstOracle {
    file_number: u64,
    data_block_count: u64,
    entry_count: u64,
    deletion_count: u64,
    raw_key_size: u64,
    raw_value_size: u64,
    data_size: u64,
    index_size: u64,
    filter_size: u64,
}

#[derive(Debug)]
struct RocksDbLatestStateRow {
    column_family_id: u32,
    column_family_name: String,
    point_mutation_count: u64,
    sst_point_mutation_count: u64,
    wal_point_mutation_count: u64,
    range_mutation_count: u64,
    sst_range_mutation_count: u64,
    wal_range_mutation_count: u64,
    latest_value_count: u64,
    deleted_key_count: u64,
    delete_decision_count: u64,
    single_delete_decision_count: u64,
    range_delete_decision_count: u64,
    merge_resolved_count: u64,
    merge_operand_count: u64,
    range_hidden_version_count: u64,
    smallest_sequence: Option<u64>,
    largest_sequence: Option<u64>,
    sharding_sha256: String,
    point_sha256: String,
    range_sha256: String,
    latest_state_sha256: String,
}

#[derive(Debug, PartialEq, Eq)]
struct SourceDbReadOnlySnapshot {
    source_id: String,
    length: u64,
    modified_at: SystemTime,
    boundary_sha256: String,
    full_sha256: Option<String>,
}

#[test]
#[ignore = "requires the private six-member PVE E01 cluster fixture"]
fn real_pve_cluster_import_attempts_every_member_and_isolates_source_databases() {
    let cpu_capacity = cpu_budget::configured_capacity();
    let _cpu_budget = cpu_budget::enter(cpu_capacity);
    init_test_tracing();
    let fixture_root = required_fixture_root();
    let plan = plan_image_batch(&fixture_root, Some("pve-cluster".to_string()))
        .expect("plan PVE cluster import");
    assert_plan(&fixture_root, &plan);

    let (_temp, case_root) = pve_case_root("pve-cluster-case");
    let case_id = CaseId("pve-cluster-import-regression".to_string());
    let mut case_conn = create_case_database(&case_root, &case_id);
    let job_id = JobRepo::new(&case_conn)
        .create(&case_id.0, "linux-cluster-import")
        .expect("create cluster import job");
    let total_started = Instant::now();
    let cancel_token = Arc::new(AtomicBool::new(false));
    let scheduler_before = import_core::catalog::global_import_activity().snapshot();
    let submission_started = Instant::now();
    let run = submit_structure_import(StructureImportRequest {
        connection: &mut case_conn,
        case_root: &case_root,
        case_id: &case_id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources: plan
            .member_import_configs()
            .expect("prepare PVE import inputs"),
        evidence_set: Some(&plan),
        max_import_workers: Some(cpu_capacity),
        max_analysis_workers: Some(cpu_capacity),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit PVE unified import");
    let submission_elapsed = submission_started.elapsed();
    assert!(JobRepo::new(&case_conn).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let execution_started = Instant::now();
    let result = execute_structure_run(StructureRunExecution {
        connection: &mut case_conn,
        case_root: &case_root,
        active_case_id: &case_id,
        owner: &owner,
        cancel: &cancel_token,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    });
    let execution_elapsed = execution_started.elapsed();
    let scheduler_after = import_core::catalog::global_import_activity().snapshot();
    eprintln!(
        "PVE scheduler: activeBefore={} activeAfter={} peakSources={} rssMb={} peakRssMb={}",
        scheduler_before.active_sources,
        scheduler_after.active_sources,
        scheduler_after.peak_active_sources,
        import_core::processing::current_rss_mb(),
        import_core::processing::peak_rss_mb()
    );
    eprintln!(
        "PVE cluster timing: submissionMs={} executionMs={} totalMs={}",
        submission_elapsed.as_millis(),
        execution_elapsed.as_millis(),
        total_started.elapsed().as_millis()
    );
    phase_evidence::emit(&case_conn, &case_id, &owner);
    let state = result.expect("complete PVE unified import and automatic derived processing");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&mut case_conn, &case_root, &owner, state)
        .expect("publish PVE import outcome");
    let import_set = ImportBatchRepo::new(&case_conn)
        .find_members(&plan.import_set_id)
        .expect("query evidence-set members");
    eprintln!(
        "PVE cluster outcome: runner={state:?}, members={}, ready={}, failed={}",
        import_set.len(),
        import_set
            .iter()
            .filter(|member| matches!(member.import_state.as_str(), "ready" | "ready_metadata"))
            .count(),
        import_set
            .iter()
            .filter(|member| member.import_state == "failed")
            .count(),
    );
    for member in &import_set {
        eprintln!(
            "PVE registered member: index={} state={} source={:?} error={:?}",
            member.member_index, member.import_state, member.data_source_id, member.last_error
        );
    }
    let sources = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .expect("query diagnostic data sources");
    for source in &sources {
        let storage = DataSourceRepo::new(&case_conn)
            .find_storage(&source.id)
            .expect("query diagnostic source storage")
            .expect("diagnostic source storage");
        let source_db_path = source_db::source_db_path(&case_root, &source.id);
        let file_count = if source_db_path.exists() {
            SourceReadSession::open_at_path(&source_db_path)
                .ok()
                .and_then(|conn| FileRepo::new(&conn).count_by_data_source(&source.id).ok())
        } else {
            None
        };
        eprintln!(
            "PVE member outcome: name={} state={} files={file_count:?} error={:?}",
            source.name, storage.import_state, storage.last_error
        );
    }
    let parent_snapshots = capture_rbd_parent_source_snapshots(&case_conn, &case_root, &case_id);
    assert_control_database_is_tree_free(&case_conn);
    assert_manifest(&case_root, &plan);
    assert_member_storage_and_content(&case_conn, &case_root, &case_id, &plan);
    let ceph_scope_id = runtime_evidence::ceph_scope(&case_conn, &case_root, &owner);
    assert_derived_rbd_sources(&case_conn, &case_root, &case_id, &ceph_scope_id);
    assert_derived_rbd_automatic_processing(&mut case_conn, &case_root, &case_id, &owner);
    assert_parent_source_snapshots_unchanged(&case_conn, &case_root, &case_id, &parent_snapshots);
    assert_job_outcome(&case_conn, &job_id);
    let rbd = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == domain::DataSourceKind::CephRbd)
        .unwrap();
    let published = runtime_evidence::processing(&case_conn, &case_root, &owner, &rbd.id);
    drop(case_conn);
    let reopened = persistence_sqlite::CaseReadSession::open(&case_root.join("app.db")).unwrap();
    let restored = runtime_evidence::processing(&reopened, &case_root, &owner, &rbd.id);
    runtime_evidence::assert_linux_processing(&restored);
    assert_eq!(restored, published);
    assert!(
        restored["artifacts"]["counts"]["artifactRecords"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(restored["artifacts"]["counts"]["retryableFailures"], 0);
    eprintln!("PVE reopened RBD: unique processing outputs and verified receipts preserved");
}

fn pve_case_root(case_name: &str) -> (Option<TempDir>, PathBuf) {
    if let Some(output_root) = std::env::var_os(PVE_CASE_OUTPUT_ROOT_ENV) {
        let output_root = PathBuf::from(output_root);
        assert!(
            output_root.is_absolute(),
            "{PVE_CASE_OUTPUT_ROOT_ENV} must be an absolute path"
        );
        std::fs::create_dir_all(&output_root).expect("create retained PVE output root");
        let case_root = output_root.join(case_name);
        assert!(
            !case_root.exists(),
            "retained PVE case path already exists: {}",
            case_root.display()
        );
        std::fs::create_dir_all(&case_root).expect("create retained PVE case directory");
        eprintln!("PVE retained case root: {}", case_root.display());
        return (None, case_root);
    }

    let temp = test_workspace();
    let case_root = temp.path().join(case_name);
    std::fs::create_dir_all(&case_root).expect("create temporary PVE case directory");
    (Some(temp), case_root)
}

fn test_workspace() -> TempDir {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/desktop-structure-import");
    std::fs::create_dir_all(&parent).expect("create desktop import test workspace");
    tempfile::tempdir_in(parent).expect("create isolated desktop import workspace")
}

#[test]
#[ignore = "requires the private PVE E01 cluster fixture"]
fn real_pve_bluestore_member_persists_semantic_snapshot() {
    init_test_tracing();
    let fixture_root = required_fixture_root();
    let mut plan = plan_image_batch(&fixture_root, Some("pve-cluster".to_string()))
        .expect("plan PVE cluster import");
    plan.members.retain(|member| {
        member
            .source_name
            .eq_ignore_ascii_case("server01-disk02.E01")
    });
    assert_eq!(plan.members.len(), 1, "server01 BlueStore member");
    plan.members[0].member_index = 0;

    let (_temp, case_root) = pve_case_root("pve-bluestore-case");
    let case_id = CaseId("pve-bluestore-import-regression".to_string());
    let mut case_conn = create_case_database(&case_root, &case_id);
    let job_id = JobRepo::new(&case_conn)
        .create(&case_id.0, "pve-bluestore-import")
        .expect("create import job");
    let run = submit_structure_import(StructureImportRequest {
        connection: &mut case_conn,
        case_root: &case_root,
        case_id: &case_id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources: plan
            .member_import_configs()
            .expect("prepare BlueStore input"),
        evidence_set: Some(&plan),
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit BlueStore import");
    assert!(JobRepo::new(&case_conn).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut case_conn,
        case_root: &case_root,
        active_case_id: &case_id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute BlueStore import");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&mut case_conn, &case_root, &owner, state)
        .expect("publish BlueStore import outcome");
    let source = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .expect("query data sources")
        .into_iter()
        .next()
        .expect("imported BlueStore source");
    assert_bluestore_source(&case_conn, &case_root, &source);
}

#[test]
#[ignore = "requires the private three-OSD PVE RBD fixture"]
fn real_pve_rbd_head_image_byte_oracle() {
    init_test_tracing();
    let (_temp, case_root) = prepare_rbd_oracle_case();
    let (replicas, osd_ids) = load_rbd_replicas(&case_root);
    assert_eq!(osd_ids, vec![0, 1, 2]);

    let descriptors = discover_rbd_images_from_case_storage(&case_root, &replicas)
        .expect("discover replicated RBD images");
    let descriptor = descriptors
        .into_iter()
        .find(|descriptor| descriptor.metadata.id == PVE_RBD_IMAGE_ID)
        .expect("vm-100 RBD image");
    assert_eq!(descriptor.metadata.name, PVE_RBD_IMAGE_NAME);
    assert_eq!(descriptor.metadata.data_pool_id, PVE_RBD_POOL_ID);
    assert_eq!(descriptor.metadata.image_size, 60 * 1024 * 1024 * 1024);
    assert_eq!(descriptor.metadata.order, 22);
    assert_eq!(descriptor.metadata.features, 0x3d);
    assert_eq!(descriptor.context.operation_features, 0);
    assert!(!descriptor.context.has_parent);

    let provider = SourceDbRadosObjectProvider::new_with_policy(
        replicas,
        descriptor.metadata.data_pool_id,
        Vec::new(),
        ceph_reconstruction::ceph_reconstruction::RbdReplicaPolicy::trusted_pool(
            PVE_RBD_POOL_ID,
            3,
            2,
            "osdmap:epoch-17",
            Some(17),
            None,
        )
        .unwrap(),
    )
    .expect("open closed RBD replica provider");
    let mut reader =
        open_rbd_head_image(&descriptor, Box::new(provider)).expect("open RBD head image");
    let probe =
        datasource_service::detect_image_filesystem(&mut reader).expect("probe RBD filesystem");
    assert!(!probe.partitions.is_empty(), "RBD partition table");
    assert!(
        !probe.candidates.is_empty(),
        "RBD image must expose a supported filesystem candidate"
    );

    let partition = probe
        .partitions
        .iter()
        .find(|partition| {
            partition.offset > 0
                && matches!(
                    partition.status,
                    PartitionStatus::Supported | PartitionStatus::Expanded
                )
        })
        .expect("supported RBD partition");
    let candidate = probe
        .candidates
        .iter()
        .find(|candidate| candidate.offset == partition.offset)
        .or_else(|| probe.candidates.first())
        .expect("RBD filesystem candidate");
    let object_size = 1u64 << descriptor.metadata.order;
    let filesystem_offset = filesystem_oracle_offset(candidate.kind, candidate.offset);
    let probes = [
        ("image-head", 0),
        ("object-boundary", object_size - 2048),
        ("partition-head", partition.offset),
        ("filesystem-superblock", filesystem_offset),
        ("image-tail", descriptor.metadata.image_size - 4096),
    ];
    let mut hashes = Vec::with_capacity(probes.len());
    for (label, offset) in probes {
        let digest = hash_reader_range(&mut reader, offset, 4096);
        eprintln!("RBD_BYTE_ORACLE label={label} offset={offset} sha256={digest}");
        hashes.push((label, digest));
    }
    assert_rbd_oracle_hashes(&hashes);
    eprintln!(
        "RBD_LAYOUT_ORACLE partitions={:?} candidate_kind={:?} candidate_offset={} warnings={:?}",
        probe
            .partitions
            .iter()
            .map(|partition| (
                partition.index,
                partition.kind_label.as_str(),
                partition.offset,
                partition.length,
                partition.status
            ))
            .collect::<Vec<_>>(),
        candidate.kind,
        candidate.offset,
        probe.warnings
    );
}

#[test]
#[ignore = "requires a retained PVE case with imported OSD source databases"]
fn real_pve_rbd_materializes_vm_tree_from_retained_cluster() {
    let _cpu_budget = cpu_budget::enter(cpu_budget::configured_capacity());
    init_test_tracing();
    let case_root = std::env::var_os(PVE_RBD_CASE_ROOT_ENV)
        .map(PathBuf::from)
        .expect("FORENSICS_PVE_RBD_CASE_ROOT must point to a retained PVE case root");
    let case_conn = CaseWriteSession::open_existing(&case_root.join("app.db"))
        .expect("open retained PVE case database");
    case_conn
        .run_migrations()
        .expect("migrate retained PVE case database");
    let meta = CaseRepo::new(&case_conn)
        .list_all()
        .expect("list cases")
        .into_iter()
        .next()
        .expect("retained case");
    let case_id = meta.id.clone();
    let active = source_kernel::source_db::ActiveCase::new(meta, case_root.clone(), case_conn);
    let mut session = active
        .write_session()
        .expect("open retained active case session");
    let case_conn = &mut *session;
    let require_ready = std::env::var_os("FORENSICS_PVE_RBD_REQUIRE_READY").is_some();
    let catalog_rebuild = std::env::var_os(PVE_RBD_CATALOG_REBUILD_ENV).is_some();
    assert!(
        !(require_ready && catalog_rebuild),
        "retained ready replay and Catalog rebuild are mutually exclusive"
    );
    if require_ready {
        let ready_derived = DataSourceRepo::new(&case_conn)
            .find_by_case(&case_id)
            .expect("query retained derived sources")
            .into_iter()
            .filter(|source| source.kind == domain::DataSourceKind::CephRbd)
            .filter(|source| {
                DataSourceRepo::new(&case_conn)
                    .find_storage(&source.id)
                    .expect("query retained derived storage")
                    .is_some_and(|storage| storage.import_state == "ready")
            })
            .count();
        assert_eq!(
            ready_derived, 1,
            "retained performance mode requires an already materialized ready RBD source"
        );
    }
    let parent_snapshots = capture_rbd_parent_source_snapshots(&case_conn, &case_root, &case_id);

    let started = Instant::now();
    let job_id = JobRepo::new(&case_conn)
        .create(&case_id.0, "Retained PVE structure import")
        .expect("create retained PVE run job");
    let sources = runtime_evidence::registered_inputs(&case_conn, &case_id);
    let run = submit_structure_import(StructureImportRequest {
        connection: case_conn,
        case_root: &case_root,
        case_id: &case_id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources,
        evidence_set: None,
        max_import_workers: None,
        max_analysis_workers: None,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit retained PVE run");
    assert!(JobRepo::new(&case_conn).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: case_conn,
        case_root: &case_root,
        active_case_id: &case_id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute retained PVE run");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(case_conn, &case_root, &owner, state)
        .expect("publish retained PVE outcome");
    let materialized = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .expect("query retained PVE outputs")
        .into_iter()
        .filter(|source| source.kind == domain::DataSourceKind::CephRbd)
        .collect::<Vec<_>>();
    eprintln!(
        "PVE_RBD_MATERIALIZE elapsedMs={} sources={}",
        started.elapsed().as_millis(),
        materialized.len()
    );
    if require_ready {
        assert!(
            started.elapsed() <= Duration::from_secs(5),
            "ready derived-source reuse exceeded 5 seconds and may have regressed to full Catalog work"
        );
    }

    assert_eq!(materialized.len(), 1);
    assert_parent_source_snapshots_unchanged(&case_conn, &case_root, &case_id, &parent_snapshots);
    let ceph_scope_id = runtime_evidence::ceph_scope(&case_conn, &case_root, &owner);
    assert_derived_rbd_sources(&case_conn, &case_root, &case_id, &ceph_scope_id);
    if catalog_rebuild {
        return;
    }
    let cold_artifact_replay = std::env::var_os(PVE_RBD_COLD_ARTIFACT_REPLAY_ENV).is_some();
    if cold_artifact_replay {
        clear_derived_artifact_checkpoints(&case_conn, &case_root, &materialized[0].id);
    }
    let analysis_job = JobRepo::new(&case_conn)
        .create(&case_id.0, "Retained PVE analysis replay")
        .expect("create retained analysis job");
    let sources = runtime_evidence::registered_inputs(&case_conn, &case_id);
    let analysis = submit_structure_import(StructureImportRequest {
        connection: case_conn,
        case_root: &case_root,
        case_id: &case_id,
        job_id: &analysis_job,
        client_request_key: &analysis_job.0,
        sources,
        evidence_set: None,
        max_import_workers: None,
        max_analysis_workers: None,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit retained analysis replay");
    assert!(JobRepo::new(&case_conn).start(&analysis_job).unwrap());
    let analysis_owner = analysis.run.registration.owner;
    let state = execute_structure_run(StructureRunExecution {
        connection: case_conn,
        case_root: &case_root,
        active_case_id: &case_id,
        owner: &analysis_owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute retained analysis replay");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(case_conn, &case_root, &analysis_owner, state)
        .expect("publish retained analysis replay");
    if cold_artifact_replay {
        assert_cold_artifact_phase_metrics(
            &case_conn,
            &case_root,
            &analysis_owner,
            &materialized[0].id,
            PVE_RBD_FILE_COUNT,
        );
        let replay_job = JobRepo::new(&case_conn)
            .create(&case_id.0, "Retained PVE checkpoint replay")
            .expect("create checkpoint replay job");
        let sources = runtime_evidence::registered_inputs(&case_conn, &case_id);
        let replay = submit_structure_import(StructureImportRequest {
            connection: case_conn,
            case_root: &case_root,
            case_id: &case_id,
            job_id: &replay_job,
            client_request_key: &replay_job.0,
            sources,
            evidence_set: None,
            max_import_workers: None,
            max_analysis_workers: None,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .expect("submit checkpoint replay");
        assert!(JobRepo::new(&case_conn).start(&replay_job).unwrap());
        let replay_owner = replay.run.registration.owner;
        let state = execute_structure_run(StructureRunExecution {
            connection: case_conn,
            case_root: &case_root,
            active_case_id: &case_id,
            owner: &replay_owner,
            cancel: &cancel,
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .expect("execute checkpoint replay");
        assert_eq!(state, RunState::Succeeded);
        publish_import_outcome(case_conn, &case_root, &replay_owner, state)
            .expect("publish checkpoint replay outcome");
        assert_idempotent_artifact_phase_metrics(
            &case_conn,
            &case_root,
            &replay_owner,
            &materialized[0].id,
        );
    }
    assert_derived_rbd_automatic_processing(case_conn, &case_root, &case_id, &analysis_owner);
    assert_parent_source_snapshots_unchanged(&case_conn, &case_root, &case_id, &parent_snapshots);
}

fn clear_derived_artifact_checkpoints(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) {
    let source_conn = SourceWriteSession::open_registered(case_conn, case_root, data_source_id)
        .expect("open derived source for cold artifact replay");
    persistence_source::test_fixtures::clear_analysis_candidate_scan_checkpoints(&source_conn)
        .expect("clear derived artifact checkpoints");
}

fn assert_cold_artifact_phase_metrics(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    owner: &RunOwner,
    data_source_id: &DataSourceId,
    max_file_count: u64,
) {
    let stats = artifact_phase_stats(case_conn, case_root, owner, data_source_id);
    let scanned = required_u64(&stats, "scannedCount");
    let source_reads = required_u64(&stats, "sourceReadCount");
    let source_read_elapsed_ms = required_u64(&stats, "sourceReadElapsedMs");
    let processing_elapsed_ms = required_u64(&stats, "processingElapsedMs");
    assert!(scanned > 0 && scanned <= max_file_count);
    assert_eq!(
        source_reads, scanned,
        "cold artifact replay must read every non-checkpointed candidate"
    );
    assert!(source_read_elapsed_ms > 0);
    assert!(processing_elapsed_ms >= source_read_elapsed_ms);
    assert!(required_u64(&stats, "sourceReadAvgMicros") > 0);
    assert_eq!(
        required_u64(&stats, "radosReadPlanSessionInitializations"),
        PVE_RBD_REPLICA_COUNT as u64,
        "each immutable BlueStore parent source must initialize one read-plan session"
    );
    assert!(
        required_u64(&stats, "radosPlanCacheMisses")
            >= required_u64(&stats, "radosReadPlanSessionInitializations"),
        "object-plan misses must not reinitialize source-level bindings"
    );
    assert!(stats["rssMb"].is_number());
    assert!(stats["peakRssMb"].is_number());
    eprintln!("PVE_RBD_ARTIFACT_COLD stats={stats}");
}

fn assert_idempotent_artifact_phase_metrics(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    owner: &RunOwner,
    data_source_id: &DataSourceId,
) {
    let stats = artifact_phase_stats(case_conn, case_root, owner, data_source_id);
    let scanned = required_u64(&stats, "scannedCount");
    assert_eq!(
        required_u64(&stats, "sourceReadCount"),
        0,
        "checkpoint replay must not read derived evidence bytes"
    );
    assert_eq!(
        required_u64(&stats, "checkpointHitCount"),
        scanned,
        "every idempotent replay candidate must resolve from a checkpoint"
    );
    eprintln!("PVE_RBD_ARTIFACT_IDEMPOTENT stats={stats}");
}

fn artifact_phase_stats(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    owner: &RunOwner,
    data_source_id: &DataSourceId,
) -> serde_json::Value {
    let outputs = runtime_evidence::processing(case_conn, case_root, owner, data_source_id);
    outputs
        .get("artifacts")
        .expect("actual artifact activity Snapshot")["details"]
        .clone()
}

fn required_u64(value: &serde_json::Value, field: &str) -> u64 {
    value[field]
        .as_u64()
        .unwrap_or_else(|| panic!("artifact phase stats field '{field}' is missing: {value}"))
}

#[test]
#[ignore = "requires a retained PVE case with imported cluster data"]
fn real_pve_cluster_asserts_retained_source_isolation_and_derived_rbd() {
    init_test_tracing();
    let fixture_root = required_fixture_root();
    let mut plan = plan_image_batch(&fixture_root, Some("pve-cluster".to_string()))
        .expect("plan retained PVE cluster");
    let case_root = std::env::var_os(PVE_RBD_CASE_ROOT_ENV)
        .map(PathBuf::from)
        .expect("FORENSICS_PVE_RBD_CASE_ROOT must point to a retained PVE case root");
    let case_conn =
        CaseReadSession::open(&case_root.join("app.db")).expect("open retained PVE case database");
    let ceph_scope_id = persistence_sqlite::test_fixtures::desktop_first_ceph_scope_id(&case_conn)
        .expect("query retained Ceph scope id")
        .expect("retained Ceph scope");
    let case_id = CaseRepo::new(&case_conn)
        .list_all()
        .expect("list retained cases")
        .into_iter()
        .next()
        .expect("retained case")
        .id;
    plan.import_set_id = persistence_sqlite::test_fixtures::import_batches(&case_conn, &case_id)
        .expect("query retained evidence sets")
        .into_iter()
        .next()
        .expect("retained evidence set")
        .id;

    assert_control_database_is_tree_free(&case_conn);
    assert_manifest(&case_root, &plan);
    assert_member_storage_and_content(&case_conn, &case_root, &case_id, &plan);
    assert_derived_rbd_sources(&case_conn, &case_root, &case_id, &ceph_scope_id);
}

fn prepare_rbd_oracle_case() -> (Option<TempDir>, PathBuf) {
    if let Some(case_root) = std::env::var_os(PVE_RBD_CASE_ROOT_ENV).map(PathBuf::from) {
        assert!(
            case_root.join("app.db").is_file(),
            "{PVE_RBD_CASE_ROOT_ENV} must point to a retained case root"
        );
        return (None, case_root);
    }

    let fixture_root = required_fixture_root();
    let mut plan = plan_image_batch(&fixture_root, Some("pve-rbd-oracle".to_string()))
        .expect("plan PVE RBD import");
    plan.members
        .retain(|member| member.source_name.ends_with("-disk02.E01"));
    assert_eq!(plan.members.len(), PVE_RBD_REPLICA_COUNT);
    for (index, member) in plan.members.iter_mut().enumerate() {
        member.member_index = index as u32;
    }

    let (temp, case_root) = pve_case_root("pve-rbd-byte-oracle-case");
    let case_id = CaseId("pve-rbd-byte-oracle-regression".to_string());
    let mut case_conn = create_case_database(&case_root, &case_id);
    let job_id = JobRepo::new(&case_conn)
        .create(&case_id.0, "pve-rbd-byte-oracle-import")
        .expect("create RBD oracle import job");
    let run = submit_structure_import(StructureImportRequest {
        connection: &mut case_conn,
        case_root: &case_root,
        case_id: &case_id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources: plan
            .member_import_configs()
            .expect("prepare BlueStore replicas"),
        evidence_set: Some(&plan),
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit BlueStore replica import");
    assert!(JobRepo::new(&case_conn).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut case_conn,
        case_root: &case_root,
        active_case_id: &case_id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute BlueStore replica import");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&mut case_conn, &case_root, &owner, state)
        .expect("publish BlueStore replica import outcome");
    (temp, case_root)
}

fn load_rbd_replicas(case_root: &Path) -> (Vec<RadosReplicaSource>, Vec<u32>) {
    let case_conn =
        CaseReadSession::open(&case_root.join("app.db")).expect("open RBD oracle case database");
    let case_id = CaseRepo::new(&case_conn)
        .list_all()
        .expect("list RBD oracle cases")
        .into_iter()
        .min_by_key(|case| case.created_at)
        .expect("RBD oracle case id")
        .id;
    let sources = DataSourceRepo::new(&case_conn)
        .find_by_case(&case_id)
        .expect("query RBD replica sources")
        .into_iter()
        .filter(|source| {
            matches!(
                source.kind,
                domain::DataSourceKind::E01 | domain::DataSourceKind::Raw
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(sources.len(), PVE_RBD_REPLICA_COUNT);

    let mut replicas = sources
        .into_iter()
        .map(|source| {
            let source_db_path = source_db::source_db_path(case_root, &source.id);
            let source_conn = SourceReadSession::open_at_path(&source_db_path)
                .expect("open RBD replica source database");
            let inventory = CephOsdRepo::new(&source_conn)
                .find_by_data_source(&source.id.0)
                .expect("query RBD replica inventory")
                .into_iter()
                .next()
                .expect("RBD replica inventory");
            let inventory_id = inventory.id;
            let osd_id = inventory.whoami.expect("RBD replica OSD id");
            let ceph_fsid = inventory.ceph_fsid.expect("RBD replica cluster FSID");
            assert_eq!(ceph_fsid, PVE_CLUSTER_FSID);
            let replica = RadosReplicaSource::new(source.id, inventory_id, source_db_path)
                .expect("bind RBD replica source");
            (osd_id, replica)
        })
        .collect::<Vec<_>>();
    replicas.sort_unstable_by_key(|(osd_id, _)| *osd_id);
    let osd_ids = replicas.iter().map(|(osd_id, _)| *osd_id).collect();
    let replicas = replicas.into_iter().map(|(_, replica)| replica).collect();
    (replicas, osd_ids)
}

fn filesystem_oracle_offset(kind: ImageFilesystemKind, base: u64) -> u64 {
    match kind {
        ImageFilesystemKind::Ext4 => base + 1024,
        ImageFilesystemKind::Btrfs => base + 64 * 1024,
        ImageFilesystemKind::LvmPool => base + 512,
        ImageFilesystemKind::Ntfs
        | ImageFilesystemKind::Fat
        | ImageFilesystemKind::Exfat
        | ImageFilesystemKind::Iso9660
        | ImageFilesystemKind::BitLocker
        | ImageFilesystemKind::Xfs
        | ImageFilesystemKind::F2fs
        | ImageFilesystemKind::Erofs => base,
    }
}

fn hash_reader_range(
    reader: &mut ceph_reconstruction::ceph_reconstruction::RbdEvidenceReader,
    offset: u64,
    length: usize,
) -> String {
    reader
        .seek(SeekFrom::Start(offset))
        .expect("seek RBD oracle range");
    let mut bytes = vec![0u8; length];
    reader
        .read_exact(&mut bytes)
        .expect("read RBD oracle range");
    infrastructure::hashing::sha256_bytes(&bytes)
}

fn assert_rbd_oracle_hashes(hashes: &[(&str, String)]) {
    let expected = [
        (
            "image-head",
            "249a056f59ea7ecc4124856f78970f2622778e8bdc75146f95df3d2fdcd3d330",
        ),
        (
            "object-boundary",
            "546e6c33dbeaa8369263dfdae6312012850f965235301680680f4a2b93065924",
        ),
        (
            "partition-head",
            "7b8aaced722dc78ada3d1d9a15a57ef816703cd5fd8564693ec958a124af426b",
        ),
        (
            "filesystem-superblock",
            "7b8aaced722dc78ada3d1d9a15a57ef816703cd5fd8564693ec958a124af426b",
        ),
        (
            "image-tail",
            "ad7facb2586fc6e966c004d7d1d16b024f5805ff7cb47c7a85dabd8b48892ca7",
        ),
    ];
    assert_eq!(hashes.len(), expected.len());
    for ((label, actual), (expected_label, expected_hash)) in hashes.iter().zip(expected) {
        assert_eq!(*label, expected_label);
        assert_eq!(actual.len(), 64);
        assert_eq!(actual, expected_hash, "RBD byte oracle changed for {label}");
    }
}

fn init_test_tracing() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
            )
            .with_test_writer()
            .try_init();
    });
}

fn required_fixture_root() -> PathBuf {
    let root = std::env::var_os(PVE_CLUSTER_ROOT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {PVE_CLUSTER_ROOT_ENV} before running this ignored test"));
    assert!(root.is_dir(), "PVE fixture root is not a directory");
    root
}

fn assert_plan(fixture_root: &Path, plan: &ImageBatchPlan) {
    let fixture_root = fixture_root
        .canonicalize()
        .expect("canonical PVE fixture root");
    assert_eq!(plan.root_path, fixture_root);
    assert_eq!(plan.members.len(), PVE_MEMBER_COUNT);
    for (expected_index, (member, expected_relative_path)) in plan
        .members
        .iter()
        .zip(PVE_MEMBER_RELATIVE_PATHS)
        .enumerate()
    {
        let expected_path = fixture_root.join(expected_relative_path);
        let expected_name = expected_path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("PVE member file name");
        assert_eq!(member.member_index, expected_index as u32);
        assert_eq!(member.source_path, expected_path);
        assert_eq!(member.source_name, expected_name);
        assert!(
            member
                .source_path
                .extension()
                .is_some_and(|extension| extension == "E01"),
            "PVE member must use the exact .E01 primary segment name: {}",
            member.source_path.display()
        );
    }
}

fn create_case_database(case_root: &Path, case_id: &CaseId) -> CaseWriteSession {
    std::fs::create_dir_all(case_root.join("cache"))
        .expect("create case cache directory required by data-source lifecycle");
    let conn =
        CaseWriteSession::open_or_create(&case_root.join("app.db")).expect("create app database");
    conn.run_migrations().expect("run app migrations");
    let now = chrono::Utc::now();
    CaseRepo::new(&conn)
        .create(&CaseMeta {
            id: case_id.clone(),
            name: "PVE Cluster Import Regression".to_string(),
            number: None,
            examiner: Some("real-sample-regression".to_string()),
            notes: Some("Six-member serial PVE import isolation regression".to_string()),
            created_at: now,
            updated_at: now,
        })
        .expect("insert case");
    conn
}

fn assert_job_outcome(case_conn: &(impl CaseReadAccess + ?Sized), job_id: &domain::JobId) {
    let job = JobRepo::new(case_conn)
        .list_recent(20)
        .expect("query jobs")
        .into_iter()
        .find(|job| job.id.0 == job_id.0)
        .expect("cluster import job");
    assert_eq!(job.status, "completed");
    assert_eq!(job.failed_count, 0);
    assert!(!job.partial);
}

fn assert_control_database_is_tree_free(case_conn: &(impl CaseReadAccess + ?Sized)) {
    let catalog_objects = persistence_sqlite::test_fixtures::file_catalog_object_count(case_conn)
        .expect("inspect app catalog objects");
    assert_eq!(
        catalog_objects, 0,
        "app.db must not contain a file catalog table or view"
    );
}

fn assert_manifest(case_root: &Path, plan: &ImageBatchPlan) {
    let manifest_path =
        source_reconstruction::import_batch::import_manifest_path(case_root, &plan.import_set_id)
            .unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest_path).expect("read cluster manifest"))
            .expect("parse cluster manifest");
    assert_eq!(manifest["importSetId"], plan.import_set_id);
    assert_eq!(manifest["memberCount"], PVE_MEMBER_COUNT);
    assert_eq!(
        manifest["members"]
            .as_array()
            .expect("manifest members")
            .len(),
        PVE_MEMBER_COUNT
    );
}

fn assert_member_storage_and_content(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    plan: &ImageBatchPlan,
) {
    let sources = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)
        .expect("query cluster data sources");
    let member_sources = sources
        .iter()
        .filter(|source| {
            plan.members
                .iter()
                .any(|member| member.source_path == source.source_path)
        })
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        member_sources.len(),
        PVE_MEMBER_COUNT,
        "every member must be attempted and registered"
    );
    assert_unique_source_storage(case_conn, &sources);

    let mut ready_count = 0;
    let mut metadata_count = 0;
    let mut osd_ids = HashSet::new();
    let mut osd_uuids = HashSet::new();
    let mut bluefs_uuids = HashSet::new();
    let mut cluster_fsids = HashSet::new();
    for member in &plan.members {
        let source = source_for_member(&member_sources, &member.source_path);
        assert_member_metadata(case_conn, source, plan, member.member_index);
        let storage = DataSourceRepo::new(case_conn)
            .find_storage(&source.id)
            .expect("query member storage")
            .expect("member storage");
        match storage.import_state.as_str() {
            "ready" => ready_count += 1,
            "ready_metadata" => metadata_count += 1,
            state => panic!("member {} ended in unexpected state {state}", source.name),
        }
        if storage.import_state == "ready" {
            assert!(
                is_host_disk(&member.source_path),
                "only PVE host disk01 members may be ready: {}",
                member.source_path.display()
            );
            assert_host_source(case_conn, case_root, source);
        } else {
            assert!(
                !is_host_disk(&member.source_path),
                "PVE host disk01 member failed unexpectedly: {} ({:?})",
                member.source_path.display(),
                storage.last_error
            );
            let inventory = assert_bluestore_source(case_conn, case_root, source);
            osd_uuids.insert(inventory.osd_uuid);
            osd_ids.insert(inventory.osd_id.expect("BlueStore OSD id"));
            cluster_fsids.insert(inventory.ceph_fsid.expect("BlueStore cluster FSID"));
            bluefs_uuids.insert(inventory.bluefs_uuid);
        }
        assert_source_database_health(case_root, source);
    }
    assert_eq!(ready_count, PVE_HOST_COUNT);
    assert_eq!(metadata_count, PVE_MEMBER_COUNT - PVE_HOST_COUNT);
    assert_logical_lvm_sources(case_conn, case_root, case_id, &sources, &member_sources);
    assert_eq!(osd_ids, HashSet::from([0, 1, 2]));
    assert_eq!(osd_uuids.len(), 3);
    assert_eq!(bluefs_uuids.len(), 3);
    assert_eq!(cluster_fsids, HashSet::from([PVE_CLUSTER_FSID.to_string()]));
    assert_eq!(
        AuditRepo::new(case_conn)
            .count_by_action("datasource.import")
            .expect("count BlueFS import audit entries"),
        3
    );
}

fn assert_derived_rbd_sources(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    ceph_scope_id: &str,
) {
    let derived_sources = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)
        .expect("query derived data sources")
        .into_iter()
        .filter(|source| source.kind == domain::DataSourceKind::CephRbd)
        .collect::<Vec<_>>();
    assert_eq!(
        derived_sources.len(),
        1,
        "the PVE fixture must materialize its single RBD VM disk"
    );
    let source = &derived_sources[0];
    assert_eq!(
        source.source_path,
        PathBuf::from(format!("ceph-rbd://{ceph_scope_id}/{PVE_RBD_IMAGE_ID}"))
    );
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&source.id)
        .expect("query derived RBD storage")
        .expect("derived RBD storage");
    assert_eq!(storage.import_state, "ready");
    assert_eq!(storage.platform, "linux");
    assert_eq!(storage.profile.as_deref(), Some("vm_disk"));

    let lineage = CephRbdLineageRepo::new(case_conn)
        .find_by_data_source(&source.id.0)
        .expect("query derived RBD lineage")
        .expect("derived RBD lineage");
    assert_eq!(lineage.lineage.parent_ceph_scope_id, ceph_scope_id);
    assert_eq!(lineage.lineage.image_id, PVE_RBD_IMAGE_ID);
    assert_eq!(lineage.lineage.image_name, PVE_RBD_IMAGE_NAME);
    assert_eq!(
        lineage.lineage.expected_replica_count as usize,
        PVE_RBD_REPLICA_COUNT
    );

    let source_conn = SourceReadSession::open_registered(case_conn, case_root, &source.id)
        .expect("open derived RBD source database");
    let record_count = FileRepo::new(&source_conn)
        .count_by_data_source(&source.id)
        .expect("count derived RBD files");
    assert_eq!(
        record_count, PVE_RBD_RECORD_COUNT,
        "derived RBD record count differs from the retained sample oracle"
    );
    let mut directory_count = 0u64;
    let mut file_count = 0u64;
    let mut total_file_size = 0u64;
    FileRepo::new(&source_conn)
        .visit_all(Some(&source.id.0), |entry| {
            match entry.entry_type {
                EntryType::Directory => directory_count += 1,
                EntryType::File => {
                    file_count += 1;
                    total_file_size = total_file_size.saturating_add(entry.size.unwrap_or(0));
                }
            }
            Ok(())
        })
        .expect("summarize derived RBD record oracle");
    assert_eq!(directory_count, PVE_RBD_DIRECTORY_COUNT);
    assert_eq!(file_count, PVE_RBD_FILE_COUNT);
    assert_eq!(total_file_size, PVE_RBD_TOTAL_FILE_SIZE);

    let mut partition_rows =
        evidence_access::datasource_service::PartitionQueryRepo::new(&source_conn)
            .source_records(&source.id.0)
            .expect("read derived RBD partitions")
            .into_iter()
            .map(|record| (record.partition_index, record.filesystem, record.status))
            .collect::<Vec<_>>();
    partition_rows.sort_by_key(|record| record.0);
    assert_eq!(
        partition_rows,
        vec![
            (0, Some("XFS".to_string()), "supported".to_string()),
            (1, Some("XFS".to_string()), "supported".to_string()),
            (2, Some("XFS".to_string()), "supported".to_string()),
        ],
        "derived RBD partition layout differs from the retained sample oracle"
    );
    assert!(
        partition_rows
            .iter()
            .all(|(_, _, status)| status != "unsupported"),
        "derived RBD source must not expose unsupported partition placeholders"
    );

    let entry_id = find_file_by_linux_suffix(&source_conn, &source.id, "/etc/passwd")
        .expect("find stable derived RBD preview file /etc/passwd");
    let global_id = GlobalFileId::new(source.id.clone(), entry_id).encode();
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        case_conn,
        case_root,
        case_id,
        &global_id.0,
    )
    .expect("resolve derived RBD catalog reference")
    .evidence_ref;
    let preview = app_services::evidence::EvidenceService::new(
        Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let handle = preview
        .open(case_conn, case_root, case_id, &reference, None)
        .expect("open derived RBD preview handle");
    let response = preview
        .read(
            case_id,
            &FileRangeRequest {
                handle_id: handle.info.handle_id.clone(),
                offset: 0,
                length: 512,
            },
        )
        .expect("read derived RBD preview range");
    preview.close(case_id, &handle.info.handle_id).unwrap();
    assert!(
        !response.range.raw_bytes.is_empty(),
        "derived RBD preview must return bytes"
    );
    assert!(
        verify_derived_source_catalog(case_conn, case_root, case_id, &source.id)
            .expect("deep-verify derived RBD Catalog"),
        "derived RBD Catalog manifest does not match its complete persisted file tree"
    );
}

fn assert_derived_rbd_automatic_processing(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    owner: &RunOwner,
) {
    let source = DataSourceRepo::new(&*case_conn)
        .find_by_case(case_id)
        .expect("query derived data sources for analysis")
        .into_iter()
        .find(|source| source.kind == domain::DataSourceKind::CephRbd)
        .expect("derived RBD source for Linux analysis");

    let processing = runtime_evidence::processing(case_conn, case_root, owner, &source.id);
    runtime_evidence::assert_linux_processing(&processing);
    let timeline_stats = &processing["timeline"]["details"];
    let file_activity_inserted = timeline_stats["fileActivityInsertedCount"]
        .as_u64()
        .expect("Timeline fileActivityInsertedCount");
    let file_activity_total = timeline_stats["fileActivityCount"]
        .as_u64()
        .expect("Timeline fileActivityCount");
    assert!(
        file_activity_total > 0,
        "Timeline phase must retain file activity events once XFS timestamps are available: {timeline_stats}"
    );
    assert!(
        file_activity_total >= file_activity_inserted,
        "Timeline file activity totals are inconsistent: {timeline_stats}"
    );
    let search_stats = &processing["search"]["details"];
    let eligible = search_stats["eligibleCount"]
        .as_u64()
        .expect("Search eligibleCount");
    let indexed = search_stats["indexedCount"]
        .as_u64()
        .expect("Search indexedCount");
    let skipped = search_stats["skippedCount"]
        .as_u64()
        .expect("Search skippedCount");
    let failed = search_stats["failedCount"]
        .as_u64()
        .expect("Search failedCount");
    assert!(eligible > 0, "Search phase found no eligible files");
    assert!(indexed > 0, "Search phase indexed no files");
    assert_eq!(
        eligible,
        indexed + skipped + failed,
        "Search phase accounting is inconsistent: {search_stats}"
    );

    let source_conn = SourceReadSession::open_registered(case_conn, case_root, &source.id)
        .expect("open analyzed derived RBD source database");
    let completed_timeline_projections =
        persistence_source::test_fixtures::completed_timeline_projection_count(&source_conn)
            .expect("query completed Timeline projections");
    assert_eq!(
        completed_timeline_projections, 2,
        "file-activity and timeline graph projections must both persist completion markers"
    );
    let linux_system_config_count = ArtifactRepo::new(&source_conn)
        .count_by_family()
        .expect("count derived VM artifact families")
        .into_iter()
        .find_map(|(family, count)| (family == "LinuxSystemConfig").then_some(count))
        .unwrap_or_default();
    assert!(
        linux_system_config_count > 0,
        "automatic finalization must persist LinuxSystemConfig artifacts"
    );
    let artifact_count = ArtifactRepo::new(&source_conn)
        .count()
        .expect("count automatic derived artifacts");
    let timeline_count = TimelineRepo::new(&source_conn)
        .count()
        .expect("count automatic derived timeline");
    assert!(artifact_count > 0, "automatic artifact projection is empty");
    assert!(timeline_count > 0, "automatic timeline projection is empty");

    let search_page = app_services::search::search_files_for_case(
        case_conn,
        case_root,
        case_id,
        &SearchFilesRequest {
            query: "passwd".to_string(),
            match_path: true,
            entry_type: SearchEntryType::File,
            extensions: Vec::new(),
            data_source_ids: vec![source.id.0.clone()],
            sort_key: SearchSortKey::Path,
            sort_direction: FileSortDirection::Asc,
            offset: 0,
            limit: 100,
            cursor: None,
        },
    )
    .expect("query automatic derived metadata search index");
    assert!(
        search_page
            .items
            .iter()
            .any(|item| item.path.replace('\\', "/").ends_with("etc/passwd")),
        "automatic metadata search index cannot resolve retained /etc/passwd path"
    );

    let job_id = JobRepo::new(&*case_conn)
        .create(&case_id.0, "Ready-source structure replay")
        .expect("create ready-source replay job");
    let sources = runtime_evidence::registered_inputs(&*case_conn, case_id);
    let replay = submit_structure_import(StructureImportRequest {
        connection: &mut *case_conn,
        case_root,
        case_id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources,
        evidence_set: None,
        max_import_workers: None,
        max_analysis_workers: None,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit ready-source structure replay");
    assert!(JobRepo::new(&*case_conn).start(&job_id).unwrap());
    let replay_owner = replay.run.registration.owner;
    let cancel = Arc::new(AtomicBool::new(false));
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut *case_conn,
        case_root,
        active_case_id: case_id,
        owner: &replay_owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute ready-source structure replay");
    if state != RunState::Succeeded {
        let runs = persistence_sqlite::repositories::StructureRunRepo::new(&*case_conn);
        let mut cursor = None;
        while let Ok(page) = runs.list_activities(
            &replay_owner.key,
            &replay_owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest {
                cursor,
                ..Default::default()
            },
        ) {
            for entry in &page.entries {
                let act = &entry.registration.activity;
                if act.state != domain::structure::ActivityState::Succeeded {
                    eprintln!(
                        "REPLAY non-succeeded activity: work_key={} state={:?} failure={:?} op={:?}",
                        act.work_key,
                        act.state,
                        act.failure,
                        entry.registration.definition.pointer("/work/operationId"),
                    );
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let mut t_cursor = None;
        while let Ok(page) = runs.list_targets(
            &replay_owner.key,
            &replay_owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest {
                cursor: t_cursor,
                ..Default::default()
            },
        ) {
            for target in &page.entries {
                if target.status != domain::structure::TargetStatus::Verified {
                    eprintln!("REPLAY non-verified target: {target:?}");
                }
            }
            t_cursor = page.next_cursor;
            if t_cursor.is_none() {
                break;
            }
        }
    }
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(case_conn, case_root, &replay_owner, state)
        .expect("publish ready-source replay outcome");
    let reopened = SourceReadSession::open_registered(case_conn, case_root, &source.id)
        .expect("reopen automatically processed derived source");
    assert_eq!(
        ArtifactRepo::new(&reopened)
            .count()
            .expect("recount derived artifacts"),
        artifact_count,
        "ready-source retry changed the artifact count"
    );
    assert_eq!(
        TimelineRepo::new(&reopened)
            .count()
            .expect("recount derived timeline"),
        timeline_count,
        "ready-source retry changed the timeline count"
    );
    let retried = runtime_evidence::processing(case_conn, case_root, &replay_owner, &source.id);
    runtime_evidence::assert_linux_processing(&retried);
    let mut expected_timeline = timeline_stats.clone();
    expected_timeline["alreadyProjected"] = serde_json::json!(true);
    expected_timeline["fileActivityInsertedCount"] = serde_json::json!(0);
    assert_eq!(
        retried["timeline"]["details"], expected_timeline,
        "ready-source retry changed Timeline phase stats"
    );

    let retried_search_generation = retried["search"]["details"]["generation"]
        .as_str()
        .expect("retried Search generation");
    assert!(
        uuid::Uuid::parse_str(retried_search_generation).is_ok(),
        "retried Search generation must be a canonical UUID: {retried_search_generation}"
    );
    assert_ne!(
        Some(retried_search_generation),
        search_stats["generation"].as_str(),
        "ready-source retry should publish a fresh Search generation"
    );
    let mut expected_search = search_stats.clone();
    expected_search["generation"] = serde_json::json!(retried_search_generation);
    assert_eq!(
        retried["search"]["details"], expected_search,
        "ready-source retry changed Search phase stats"
    );
    assert!(
        app_services::search::is_current(&*case_conn, case_root, &source.id)
            .expect("verify published Search generation after ready-source retry"),
        "ready-source retry must leave the derived Search index current"
    );
}

fn assert_unique_source_storage(
    case_conn: &(impl CaseReadAccess + ?Sized),
    sources: &[DataSource],
) {
    let mut data_source_ids = HashSet::new();
    let mut source_db_paths = HashSet::new();
    for source in sources {
        assert!(data_source_ids.insert(source.id.0.clone()));
        let storage = DataSourceRepo::new(case_conn)
            .find_storage(&source.id)
            .expect("query source storage")
            .expect("source storage");
        let rel_path = storage
            .source_db_rel_path
            .expect("source database relative path");
        assert!(source_db_paths.insert(rel_path));
    }
}

fn source_for_member<'a>(sources: &'a [DataSource], member_path: &Path) -> &'a DataSource {
    sources
        .iter()
        .find(|source| source.source_path == member_path)
        .unwrap_or_else(|| panic!("missing registered member {}", member_path.display()))
}

fn assert_member_metadata(
    case_conn: &(impl CaseReadAccess + ?Sized),
    source: &DataSource,
    plan: &ImageBatchPlan,
    expected_index: u32,
) {
    let import_sets = ImportBatchRepo::new(case_conn);
    let member = import_sets
        .find_member_by_source(&source.id.0)
        .expect("query member metadata")
        .expect("registered import-set member");
    let import_set_id = member.import_set_id;
    let member_index = member.member_index;
    let (_, member_count) = import_sets
        .identity(&import_set_id)
        .expect("query import-set identity")
        .expect("registered import set");
    assert_eq!(import_set_id, plan.import_set_id);
    assert_eq!(member_index, expected_index);
    assert_eq!(member_count as usize, PVE_MEMBER_COUNT);
}

fn assert_host_source(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    source: &DataSource,
) {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&source.id)
        .expect("query host storage")
        .expect("host storage");
    assert_eq!(storage.import_state, "ready");
    let source_conn = SourceReadSession::open_registered(case_conn, case_root, &source.id)
        .expect("open host source database");
    let files = FileRepo::new(&source_conn);
    let mut placeholder_partitions = HashSet::new();
    let mut esp_root = false;
    let mut esp_bootloader = false;
    files
        .visit_all(Some(&source.id.0), |entry| {
            let partition = files.find_partition_index_by_id(&entry.id)?;
            match partition {
                Some(index @ (1 | 3)) => {
                    let prefix = format!("__partition_placeholder__/{index}/");
                    assert!(
                        entry.is_directory()
                            && entry.parent_id.is_none()
                            && entry.path.starts_with(&prefix)
                            && evidence_access::file_service::partition_placeholder_status(&entry)
                                .is_some()
                            && placeholder_partitions.insert(index),
                        "{}: unexpected entry in non-enumerable P{index}: {}",
                        source.name,
                        entry.path
                    );
                }
                Some(2) if entry.path.is_empty() => {
                    assert!(entry.is_directory() && entry.parent_id.is_none() && !esp_root);
                    esp_root = true;
                }
                Some(2) => {
                    assert!(
                        ((entry.path == "EFI" && entry.is_directory())
                            || entry.path.starts_with("EFI/"))
                            && entry.parent_id.is_some(),
                        "{}: unexpected entry outside the EFI subtree: {}",
                        source.name,
                        entry.path
                    );
                    if entry.path.eq_ignore_ascii_case("EFI/BOOT/BOOTX64.EFI")
                        && entry.is_file()
                        && !entry.deleted
                    {
                        esp_bootloader = true;
                    }
                }
                _ => panic!(
                    "{}: unexpected partition {partition:?} for {}",
                    source.name, entry.path
                ),
            }
            Ok(())
        })
        .expect("verify physical host catalog isolation");
    assert_eq!(placeholder_partitions, HashSet::from([1, 3]));
    assert!(
        esp_root && esp_bootloader,
        "{}: incomplete EFI catalog",
        source.name
    );
}

fn assert_logical_lvm_sources(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    sources: &[DataSource],
    member_sources: &[DataSource],
) {
    let revisions = SourceRevisionRepo::new(case_conn);
    let rbd = sources
        .iter()
        .find(|source| source.kind == domain::DataSourceKind::CephRbd)
        .expect("the VM disk owns the guest volumes");
    let mut logical_sources = std::collections::HashMap::new();
    let mut guest_volumes = HashSet::new();
    for logical in sources
        .iter()
        .filter(|source| source.kind == domain::DataSourceKind::LvmLogicalVolume)
    {
        let parents = revisions
            .inputs(&case_id.0, &logical.id.0)
            .expect("read logical LVM parent sources");
        let [parent] = parents.as_slice() else {
            panic!("{} must have exactly one parent revision", logical.name);
        };
        revisions.require_current(parent).unwrap();
        if parent.source_id == rbd.id.0 {
            assert!(guest_volumes.insert(logical.name.as_str()));
            assert_guest_volume(case_conn, case_root, case_id, logical);
        } else {
            assert!(logical_sources
                .insert(parent.source_id.clone(), logical)
                .is_none());
        }
    }
    assert_eq!(logical_sources.len(), PVE_HOST_COUNT);
    assert_eq!(
        guest_volumes,
        HashSet::from(["LVM centos/root", "LVM centos/home"])
    );
    let mut file_counts = Vec::new();
    for host_source in member_sources
        .iter()
        .filter(|source| is_host_disk(&source.source_path))
    {
        let logical = logical_sources
            .get(&host_source.id.0)
            .expect("each imported host disk must publish one logical LVM source");
        assert_eq!(logical.name, "LVM pve/root");
        assert_source_database_health(case_root, logical);
        let storage = DataSourceRepo::new(case_conn)
            .find_storage(&logical.id)
            .expect("query logical LVM storage")
            .expect("logical LVM storage");
        assert_eq!(storage.import_state, "ready");
        let source_conn = SourceReadSession::open_registered(case_conn, case_root, &logical.id)
            .expect("open logical LVM source database");
        let count = FileRepo::new(&source_conn)
            .count_by_data_source(&logical.id)
            .expect("count logical LVM files");
        let expected = match host_source
            .source_path
            .file_name()
            .and_then(|name| name.to_str())
        {
            Some("server01-disk01.E01") => 62_388,
            Some("server02-disk01.E01") => 62_365,
            Some("server03-disk01.E01") => 62_390,
            _ => panic!("unexpected PVE host source {}", host_source.name),
        };
        assert_eq!(
            count, expected,
            "logical file count differs for {}",
            host_source.name
        );
        file_counts.push(count);
        for path in PVE_OS_FILES {
            assert!(
                find_file_by_linux_suffix(&source_conn, &logical.id, path).is_some(),
                "logical LVM source is missing {path}"
            );
        }
        assert_file_preview(
            case_conn,
            case_root,
            case_id,
            &source_conn,
            &logical.id,
            "/etc/passwd",
        );
    }
    file_counts.sort_unstable();
    assert_eq!(file_counts, vec![62_365, 62_388, 62_390]);
}

fn assert_guest_volume(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    logical: &DataSource,
) {
    assert_source_database_health(case_root, logical);
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&logical.id)
        .unwrap()
        .expect("guest volume storage");
    assert_eq!(storage.import_state, "ready");
    let source = SourceReadSession::open_registered(case_conn, case_root, &logical.id)
        .expect("open guest volume");
    let count = FileRepo::new(&source)
        .count_by_data_source(&logical.id)
        .unwrap();
    match logical.name.as_str() {
        "LVM centos/root" => {
            assert_eq!(count, 114_360);
            assert_file_preview(
                case_conn,
                case_root,
                case_id,
                &source,
                &logical.id,
                "/etc/passwd",
            );
        }
        "LVM centos/home" => assert_eq!(count, 2),
        name => panic!("unexpected guest volume {name}"),
    }
}

fn assert_source_database_health(case_root: &Path, source: &DataSource) {
    let source_db_path = source_db::source_db_path(case_root, &source.id);
    assert!(source_db_path.is_file(), "missing retained source database");
    assert_sqlite_wal_quiescent(&source_db_path);
    {
        let source_conn = SourceWriteSession::open_existing_at_path(&source_db_path)
            .expect("open retained source database for health checks");
        let health = persistence_source::test_fixtures::source_database_health(&source_conn)
            .expect("inspect retained source database health");
        assert_eq!(
            health.integrity_messages,
            vec!["ok".to_string()],
            "source DB integrity_check failed for {}",
            source.name
        );
        let foreign_key_violations = health.foreign_key_violations;
        assert!(
            foreign_key_violations.is_empty(),
            "source DB foreign_key_check failed for {}: {foreign_key_violations:?}",
            source.name
        );
        assert_eq!(
            health.wal_checkpoint,
            (0, 0, 0),
            "source DB WAL was not fully truncated for {}",
            source.name
        );
    }
    assert_sqlite_wal_quiescent(&source_db_path);
}

fn capture_rbd_parent_source_snapshots(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
) -> Vec<SourceDbReadOnlySnapshot> {
    let mut snapshots = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)
        .expect("query parent source databases")
        .into_iter()
        .filter(|source| source.kind != domain::DataSourceKind::CephRbd)
        .filter(|source| {
            DataSourceRepo::new(case_conn)
                .find_storage(&source.id)
                .expect("query parent source storage")
                .is_some_and(|storage| storage.import_state == "ready_metadata")
        })
        .map(|source| {
            let path = source_db::source_db_path(case_root, &source.id);
            source_db_read_only_snapshot(&source.id, &path)
        })
        .collect::<Vec<_>>();
    snapshots.sort_by(|left, right| left.source_id.cmp(&right.source_id));
    assert_eq!(
        snapshots.len(),
        PVE_RBD_REPLICA_COUNT,
        "retained RBD reconstruction requires exactly three metadata parent sources"
    );
    snapshots
}

fn assert_parent_source_snapshots_unchanged(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    expected: &[SourceDbReadOnlySnapshot],
) {
    let actual = capture_rbd_parent_source_snapshots(case_conn, case_root, case_id);
    assert_eq!(
        actual, expected,
        "RBD reconstruction changed a parent source database"
    );
}

fn source_db_read_only_snapshot(
    source_id: &DataSourceId,
    database_path: &Path,
) -> SourceDbReadOnlySnapshot {
    assert_sqlite_wal_quiescent(database_path);
    let metadata = std::fs::metadata(database_path).expect("read parent source DB metadata");
    assert!(metadata.len() > 0, "parent source DB must not be empty");
    SourceDbReadOnlySnapshot {
        source_id: source_id.0.clone(),
        length: metadata.len(),
        modified_at: metadata.modified().expect("read parent source DB mtime"),
        boundary_sha256: source_db_boundary_sha256(database_path, metadata.len()),
        full_sha256: std::env::var_os(PVE_RBD_DEEP_PARENT_HASH_ENV)
            .map(|_| infrastructure::hashing::sha256_file(database_path).expect("hash parent DB")),
    }
}

fn source_db_boundary_sha256(database_path: &Path, length: u64) -> String {
    const WINDOW: usize = 64 * 1024;
    let mut file = std::fs::File::open(database_path).expect("open parent source DB");
    let head_length = usize::try_from(length.min(WINDOW as u64)).expect("head length");
    let mut bytes = vec![0u8; head_length];
    file.read_exact(&mut bytes)
        .expect("read parent source DB head");
    if length > WINDOW as u64 {
        file.seek(SeekFrom::End(-(WINDOW as i64)))
            .expect("seek parent source DB tail");
        let mut tail = vec![0u8; WINDOW];
        file.read_exact(&mut tail)
            .expect("read parent source DB tail");
        bytes.extend_from_slice(&tail);
    }
    infrastructure::hashing::sha256_bytes(&bytes)
}

fn assert_sqlite_wal_quiescent(database_path: &Path) {
    let mut wal_path = database_path.as_os_str().to_os_string();
    wal_path.push("-wal");
    let wal_path = PathBuf::from(wal_path);
    if wal_path.exists() {
        assert_eq!(
            std::fs::metadata(&wal_path)
                .expect("read retained source database WAL metadata")
                .len(),
            0,
            "retained source database must not have pending WAL frames: {}",
            wal_path.display()
        );
    }
}

fn assert_file_preview(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &DataSourceId,
    expected_path: &str,
) {
    let entry = find_file_by_linux_suffix(source_conn, data_source_id, expected_path)
        .unwrap_or_else(|| panic!("missing imported PVE host file {expected_path}"));
    let global_id = GlobalFileId::new(data_source_id.clone(), entry).encode().0;
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        case_conn, case_root, case_id, &global_id,
    )
    .unwrap_or_else(|error| panic!("resolve catalog reference for {expected_path}: {error}"))
    .evidence_ref;
    let preview = app_services::evidence::EvidenceService::new(
        Arc::new(evidence_access::file_service::PreviewRuntimeRegistry::default()),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let handle = preview
        .open(case_conn, case_root, case_id, &reference, None)
        .unwrap_or_else(|error| panic!("open preview handle for {expected_path}: {error}"));
    let response = preview
        .read(
            case_id,
            &FileRangeRequest {
                handle_id: handle.info.handle_id.clone(),
                offset: 0,
                length: 512,
            },
        )
        .unwrap_or_else(|error| panic!("preview {expected_path}: {error}"));
    preview.close(case_id, &handle.info.handle_id).unwrap();
    assert!(
        !response.range.raw_bytes.is_empty(),
        "preview must return bytes for {expected_path}"
    );
}

fn find_file_by_linux_suffix(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &DataSourceId,
    linux_path: &str,
) -> Option<FileEntryId> {
    let suffix = linux_path
        .trim_start_matches('/')
        .replace('\\', "/")
        .to_ascii_lowercase();
    let partitions = evidence_access::datasource_service::PartitionQueryRepo::new(source_conn)
        .source_records(&data_source_id.0)
        .expect("read Linux source partition identities");
    let catalog = FileRepo::new(source_conn);
    partitions
        .into_iter()
        .filter_map(|partition| {
            catalog
                .find_by_partition_and_path_ci(
                    data_source_id,
                    partition.partition_index as usize,
                    &suffix,
                )
                .expect("query indexed Linux file path")
        })
        .filter(|entry| entry.entry_type == EntryType::File)
        .filter(|entry| {
            let normalized = entry.path.replace('\\', "/").to_ascii_lowercase();
            normalized == suffix || normalized.ends_with(&format!("/{suffix}"))
        })
        .min_by_key(|entry| entry.path.len())
        .map(|entry| entry.id)
}

fn assert_bluestore_source(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    source: &DataSource,
) -> BluestoreSourceSummary {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&source.id)
        .expect("query BlueStore storage")
        .expect("BlueStore storage");
    assert_eq!(
        storage.import_state, "ready_metadata",
        "BlueStore must be classified as metadata-only, not a POSIX filesystem"
    );
    assert!(storage.last_error.is_none());
    let source_db_path = source_db::source_db_path(case_root, &source.id);
    assert!(
        source_db_path.exists(),
        "failed member source database should remain available for diagnostics"
    );
    let source_conn =
        SourceReadSession::open_at_path(&source_db_path).expect("open failed source DB");
    assert_eq!(
        FileRepo::new(&source_conn)
            .count_by_data_source(&source.id)
            .expect("count BlueStore files"),
        0
    );
    let oracle = bluestore_oracle(source);
    let record = CephOsdRepo::new(&source_conn)
        .find_by_data_source(&source.id.0)
        .expect("query BlueStore inventory")
        .into_iter()
        .next()
        .expect("BlueStore inventory");
    let inventory = (
        record.osd_uuid,
        record.whoami,
        record.ceph_fsid,
        record.selected_epoch,
        record.valid_label_count,
        record.osd_key_present,
        record.device_size,
    );
    assert_eq!(inventory.0, oracle.osd_uuid);
    assert_eq!(inventory.1, Some(oracle.osd_id));
    assert_eq!(inventory.2.as_deref(), Some(oracle.ceph_fsid));
    assert_eq!(inventory.3, Some(oracle.selected_epoch));
    assert!(inventory.4 >= 1);
    assert!(inventory.5);
    let bluefs = CephBluefsRepo::new(&source_conn)
        .find_by_data_source(&source.id.0)
        .expect("query BlueFS superblock inventory")
        .into_iter()
        .next()
        .expect("BlueFS superblock inventory");
    assert!(!bluefs.bluefs_uuid.is_empty());
    assert_eq!(bluefs.osd_uuid, inventory.0);
    assert_eq!(bluefs.bluefs_uuid, oracle.bluefs_uuid);
    assert_eq!(bluefs.osd_uuid, oracle.osd_uuid);
    assert_eq!(bluefs.sequence, 50);
    assert_eq!(bluefs.block_size, 4096);
    assert_eq!(bluefs.crc32c, oracle.crc32c);
    assert_eq!(bluefs.shared_bdev, Some(1));
    assert_eq!(bluefs.dedicated_db, Some(false));
    assert_eq!(bluefs.dedicated_wal, Some(false));

    let extents = CephBluefsRepo::new(&source_conn)
        .find_log_extents(&bluefs.inventory_id)
        .expect("load BlueFS extents")
        .into_iter()
        .map(|extent| (extent.device_id, extent.offset, extent.length))
        .collect::<Vec<_>>();
    assert!(!extents.is_empty());
    assert_eq!(extents, vec![(1, oracle.extent_offset, 65_536)]);
    let (device_id, offset, length) = extents[0];
    assert_eq!(
        u32::from(device_id),
        bluefs.shared_bdev.expect("shared BlueFS bdev")
    );
    assert!(
        offset
            .checked_add(u64::from(length))
            .is_some_and(|end| end <= inventory.6),
        "BlueFS extent must remain inside the labeled device"
    );
    assert_bluefs_replay(&source_conn, &bluefs.inventory_id, &oracle);
    assert_rocksdb_inventory(&source_conn, &source.id.0, &oracle);
    assert_bluestore_semantics(&source_conn, source, &bluefs.inventory_id, &oracle);

    BluestoreSourceSummary {
        osd_uuid: inventory.0,
        osd_id: inventory.1,
        ceph_fsid: inventory.2,
        bluefs_uuid: bluefs.bluefs_uuid,
    }
}

fn assert_bluestore_semantics(
    source_conn: &(impl SourceReadAccess + ?Sized),
    source: &DataSource,
    inventory_id: &str,
    oracle: &BluestoreOracle,
) {
    let scan =
        persistence_source::test_fixtures::bluestore_semantic_scan(source_conn, inventory_id)
            .expect("query BlueStore semantic scan");
    let counts =
        persistence_source::test_fixtures::bluestore_semantic_row_counts(source_conn, inventory_id)
            .expect("query BlueStore semantic row counts");
    let latest_state = CephRocksdbLatestStateRepo::new(source_conn)
        .find(inventory_id)
        .expect("query BlueStore RocksDB latest state");
    assert_eq!(scan.schema_version, BLUESTORE_SEMANTIC_SCHEMA_VERSION);
    assert_eq!(scan.decode_profile, BLUESTORE_SEMANTIC_DECODE_PROFILE);
    assert!(scan.profile_complete);
    assert_eq!(
        scan.latest_state_sha256,
        latest_state_set_sha256(&latest_state),
        "semantic snapshot must bind to the persisted latest state"
    );
    assert_eq!(scan.collection_count, counts.collection_count);
    assert_eq!(scan.object_count, counts.object_count);
    assert_eq!(scan.blob_count, counts.blob_count);
    assert_eq!(scan.onode_shard_count, counts.onode_shard_count);
    assert_eq!(scan.logical_extent_count, counts.logical_extent_count);
    assert_eq!(scan.physical_extent_count, counts.physical_extent_count);
    assert_eq!(scan.checksum_chunk_count, counts.checksum_chunk_count);
    assert_eq!(scan.shared_blob_count, counts.shared_blob_count);
    assert_eq!(scan.shared_ref_extent_count, counts.shared_ref_extent_count);
    assert!(scan.object_count > 0);
    assert!(scan.blob_count > 0);
    assert!(scan.logical_extent_count > 0);
    assert!(scan.physical_extent_count > 0);
    assert!(scan.checksum_chunk_count > 0);
    assert!(scan.shared_blob_count > 0);
    assert!(scan.shared_ref_extent_count > 0);

    eprintln!(
        "BLUESTORE_SEMANTIC_ORACLE source={} semantic_sha256={} collections={} objects={} \
         blobs={} shards={} logical={} physical={} checksums={} shared={} shared_refs={}",
        source.name,
        scan.semantic_sha256,
        scan.collection_count,
        scan.object_count,
        scan.blob_count,
        scan.onode_shard_count,
        scan.logical_extent_count,
        scan.physical_extent_count,
        scan.checksum_chunk_count,
        scan.shared_blob_count,
        scan.shared_ref_extent_count,
    );
    let expected = &oracle.semantic;
    assert_eq!(scan.semantic_sha256, expected.semantic_sha256);
    assert_eq!(scan.collection_count, expected.collection_count);
    assert_eq!(scan.object_count, expected.object_count);
    assert_eq!(scan.blob_count, expected.blob_count);
    assert_eq!(scan.onode_shard_count, expected.onode_shard_count);
    assert_eq!(scan.logical_extent_count, expected.logical_extent_count);
    assert_eq!(scan.physical_extent_count, expected.physical_extent_count);
    assert_eq!(scan.checksum_chunk_count, expected.checksum_chunk_count);
    assert_eq!(scan.shared_blob_count, expected.shared_blob_count);
    assert_eq!(
        scan.shared_ref_extent_count,
        expected.shared_ref_extent_count
    );
}

fn assert_rocksdb_inventory(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &str,
    oracle: &BluestoreOracle,
) {
    let manifest = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB manifest inventory")
        .into_iter()
        .next()
        .expect("RocksDB manifest inventory");
    assert_eq!(manifest.active_manifest_path, oracle.manifest_path);
    assert_eq!(
        manifest.identity_uuid.as_deref(),
        Some(oracle.rocksdb_identity)
    );
    assert_eq!(manifest.manifest_file_number, oracle.manifest_file_number);
    assert_eq!(manifest.manifest_file_size, oracle.manifest_file_size);
    assert_eq!(manifest.logical_edit_count, 39);
    assert_eq!(manifest.comparator_name, "leveldb.BytewiseComparator");
    assert_eq!(manifest.last_sequence, oracle.rocksdb_last_sequence);
    assert_eq!(manifest.next_file_number, oracle.rocksdb_next_file_number);
    assert_eq!(manifest.log_number, oracle.rocksdb_log_number);
    assert_eq!(manifest.prev_log_number, 0);
    assert_eq!(manifest.max_column_family_id, 11);
    assert_eq!(
        manifest.min_log_number_to_keep,
        Some(oracle.rocksdb_log_number)
    );

    let column_families = load_rocksdb_column_families(source_conn, data_source_id);
    assert_eq!(
        column_families,
        vec![
            (0, "default".to_string()),
            (1, "m-0".to_string()),
            (2, "m-1".to_string()),
            (3, "m-2".to_string()),
            (4, "p-0".to_string()),
            (5, "p-1".to_string()),
            (6, "p-2".to_string()),
            (7, "O-0".to_string()),
            (8, "O-1".to_string()),
            (9, "O-2".to_string()),
            (10, "L".to_string()),
            (11, "P".to_string()),
        ]
    );
    let manifests = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB live-set manifests");
    let live_files = manifests
        .iter()
        .flat_map(|manifest| {
            CephRocksdbRepo::new(source_conn)
                .find_live_ssts(&manifest.inventory_id)
                .expect("query RocksDB live SST inventory")
        })
        .collect::<Vec<_>>();
    let bluefs_files = manifests
        .iter()
        .flat_map(|manifest| {
            CephBluefsReplayRepo::new(source_conn)
                .find_files(&manifest.inventory_id)
                .expect("query BlueFS files for RocksDB live set")
        })
        .collect::<Vec<_>>();
    let live_count = live_files.len() as u64;
    let missing_bluefs_files = live_files
        .iter()
        .filter(|live| {
            let path = format!("db/{:06}.sst", live.file_number);
            !bluefs_files
                .iter()
                .any(|file| file.inventory_id == live.inventory_id && file.path == path)
        })
        .count();
    let invalid_metadata = live_files
        .iter()
        .filter(|live| {
            live.path_id > 3
                || live.format != "newFile4"
                || live.smallest_sequence.is_none()
                || live.largest_sequence.is_none()
                || live.smallest_internal_key_length < 8
                || live.largest_internal_key_length < 8
        })
        .count();
    assert_eq!(live_count as usize, oracle.rocksdb_live_sst_count);
    assert_eq!(missing_bluefs_files, 0);
    assert_eq!(invalid_metadata, 0);

    let bluefs_ssts = bluefs_files
        .iter()
        .filter(|file| {
            file.path
                .strip_prefix("db/")
                .and_then(|name| name.strip_suffix(".sst"))
                .is_some_and(|digits| {
                    digits.len() >= 6 && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
        .collect::<Vec<_>>();
    let bluefs_sst_count = bluefs_ssts.len() as u64;
    let missing_manifest_records = bluefs_ssts
        .iter()
        .filter(|file| {
            !live_files.iter().any(|live| {
                live.inventory_id == file.inventory_id
                    && file.path == format!("db/{:06}.sst", live.file_number)
            })
        })
        .count();
    assert_eq!(bluefs_sst_count as usize, oracle.rocksdb_live_sst_count);
    assert_eq!(missing_manifest_records, 0);
    assert_sst_structure_inventory(source_conn, data_source_id, oracle);
    assert_wal_inventory(source_conn, data_source_id, oracle);
    let latest_state = load_latest_state_inventory(source_conn, data_source_id);
    assert_eq!(latest_state.len(), 12);
    assert_eq!(
        latest_state_oracle_sha256(&latest_state),
        oracle.rocksdb_latest_state_sha256,
        "per-column-family RocksDB latest-state oracle differs for OSD {}: {latest_state:#?}",
        oracle.osd_uuid,
    );
}

fn load_latest_state_inventory(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &str,
) -> Vec<RocksDbLatestStateRow> {
    let mut rows = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB latest-state manifests")
        .into_iter()
        .flat_map(|manifest| {
            CephRocksdbLatestStateRepo::new(source_conn)
                .find(&manifest.inventory_id)
                .expect("load RocksDB latest-state rows")
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| row.column_family_id);
    rows.into_iter()
        .map(|row| RocksDbLatestStateRow {
            column_family_id: row.column_family_id,
            column_family_name: row.column_family_name,
            point_mutation_count: row.point_mutation_count,
            sst_point_mutation_count: row.sst_point_mutation_count,
            wal_point_mutation_count: row.wal_point_mutation_count,
            range_mutation_count: row.range_mutation_count,
            sst_range_mutation_count: row.sst_range_mutation_count,
            wal_range_mutation_count: row.wal_range_mutation_count,
            latest_value_count: row.latest_value_count,
            deleted_key_count: row.deleted_key_count,
            delete_decision_count: row.delete_decision_count,
            single_delete_decision_count: row.single_delete_decision_count,
            range_delete_decision_count: row.range_delete_decision_count,
            merge_resolved_count: row.merge_resolved_count,
            merge_operand_count: row.merge_operand_count,
            range_hidden_version_count: row.range_hidden_version_count,
            smallest_sequence: row.smallest_sequence,
            largest_sequence: row.largest_sequence,
            sharding_sha256: row.sharding_sha256,
            point_sha256: row.point_sha256,
            range_sha256: row.range_sha256,
            latest_state_sha256: row.latest_state_sha256,
        })
        .collect()
}

fn latest_state_oracle_sha256(rows: &[RocksDbLatestStateRow]) -> String {
    let mut canonical = String::from("meow.pve.rocksdb.latest-state-oracle.v1\n");
    for row in rows {
        writeln!(
            canonical,
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{}|{}|{}|{}",
            row.column_family_id,
            row.column_family_name,
            row.point_mutation_count,
            row.sst_point_mutation_count,
            row.wal_point_mutation_count,
            row.range_mutation_count,
            row.sst_range_mutation_count,
            row.wal_range_mutation_count,
            row.latest_value_count,
            row.deleted_key_count,
            row.delete_decision_count,
            row.single_delete_decision_count,
            row.range_delete_decision_count,
            row.merge_resolved_count,
            row.merge_operand_count,
            row.range_hidden_version_count,
            row.smallest_sequence,
            row.largest_sequence,
            row.sharding_sha256,
            row.point_sha256,
            row.range_sha256,
            row.latest_state_sha256,
        )
        .expect("write latest-state oracle row");
    }
    infrastructure::hashing::sha256_bytes(canonical.as_bytes())
}

fn assert_wal_inventory(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &str,
    oracle: &BluestoreOracle,
) {
    let manifest = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB WAL manifest")
        .into_iter()
        .next()
        .expect("RocksDB WAL manifest");
    let aggregate = CephRocksdbWalRepo::new(source_conn)
        .find_aggregate(&manifest.inventory_id)
        .expect("query RocksDB WAL inventory");
    let file = aggregate
        .files
        .into_iter()
        .next()
        .expect("RocksDB WAL file");
    let actual = (
        file.wal_number,
        file.bluefs_path,
        file.post_manifest,
        file.file_size,
        file.logical_record_count,
        file.empty_batch_count,
        file.mutation_count,
        file.logical_payload_bytes,
        file.first_sequence.expect("RocksDB WAL first sequence"),
        file.last_sequence.expect("RocksDB WAL last sequence"),
    );
    assert_eq!(
        actual,
        (
            oracle.rocksdb_wal_number,
            oracle.wal_path.to_string(),
            false,
            oracle.rocksdb_wal_file_size,
            oracle.rocksdb_wal_record_count,
            oracle.rocksdb_wal_empty_batch_count,
            oracle.rocksdb_wal_mutation_count,
            oracle.rocksdb_wal_payload_bytes,
            oracle.rocksdb_wal_first_sequence,
            oracle.rocksdb_wal_last_sequence,
        )
    );
    let record_count = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB WAL record manifests")
        .into_iter()
        .map(|manifest| {
            CephRocksdbWalRepo::new(source_conn)
                .find_records_for_inventory(&manifest.inventory_id)
                .expect("count RocksDB WAL logical records")
                .len()
        })
        .sum::<usize>();
    let record_count =
        u32::try_from(record_count).expect("RocksDB WAL logical record count fits u32");
    assert_eq!(record_count, oracle.rocksdb_wal_record_count);
}

fn assert_sst_structure_inventory(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &str,
    oracle: &BluestoreOracle,
) {
    let manifests = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB SST manifests");
    let live_files = manifests
        .iter()
        .flat_map(|manifest| {
            CephRocksdbRepo::new(source_conn)
                .find_live_ssts(&manifest.inventory_id)
                .expect("query live RocksDB SST files")
        })
        .collect::<Vec<_>>();
    let inventory = manifests
        .iter()
        .flat_map(|manifest| {
            CephRocksdbSstRepo::new(source_conn)
                .find_for_inventory(&manifest.inventory_id)
                .expect("query complete RocksDB SST structure inventory")
        })
        .collect::<Vec<_>>();
    let joined = inventory
        .iter()
        .filter_map(|sst| {
            live_files
                .iter()
                .find(|live| {
                    live.inventory_id == sst.inventory_id && live.file_number == sst.file_number
                })
                .map(|live| (sst, live))
        })
        .collect::<Vec<_>>();
    let count = joined.len() as u64;
    let incomplete = joined.iter().filter(|(sst, _)| !sst.scan_complete).count();
    let invalid = joined
        .iter()
        .filter(|(sst, live)| {
            let summary: serde_json::Value = serde_json::from_str(&sst.key_space_summary_json)
                .expect("parse persisted SST key-space summary");
            sst.table_magic_hex != "88e241b785f4cff7"
                || sst.format_version != 5
                || sst.checksum_type != "xxh3"
                || sst.file_size != live.file_size
                || sst.column_family_id != live.column_family_id
                || sst.level != live.level
                || sst.original_file_number != live.file_number
                || sst.data_block_count == 0
                || sst.entry_count == 0
                || sst.key_space_summary_version != 1
                || summary["version"].as_u64() != Some(1)
                || summary["complete"] != true
        })
        .count();
    assert_eq!(count as usize, oracle.rocksdb_live_sst_count);
    assert_eq!(incomplete, 0);
    assert_eq!(invalid, 0);
    let aggregate: (u64, u64) = inventory.iter().fold((0, 0), |(blocks, entries), sst| {
        (blocks + sst.data_block_count, entries + sst.entry_count)
    });
    assert_eq!(
        aggregate,
        (
            oracle.rocksdb_sst_data_block_count,
            oracle.rocksdb_sst_entry_count,
        ),
        "aggregate SST structure inventory differs for OSD {}",
        oracle.osd_uuid
    );
    if let Some(expected) = &oracle.representative_sst {
        let sst = inventory
            .iter()
            .find(|sst| sst.file_number == expected.file_number)
            .expect("query representative SST structure inventory");
        let actual = (
            sst.data_block_count,
            sst.entry_count,
            sst.deletion_count,
            sst.raw_key_size,
            sst.raw_value_size,
            sst.data_size,
            sst.properties_index_size,
            sst.filter_size,
        );
        assert_eq!(
            actual,
            (
                expected.data_block_count,
                expected.entry_count,
                expected.deletion_count,
                expected.raw_key_size,
                expected.raw_value_size,
                expected.data_size,
                expected.index_size,
                expected.filter_size,
            )
        );
    }
}

fn load_rocksdb_column_families(
    source_conn: &(impl SourceReadAccess + ?Sized),
    data_source_id: &str,
) -> Vec<(u32, String)> {
    let mut families = CephRocksdbRepo::new(source_conn)
        .find_by_data_source(data_source_id)
        .expect("query RocksDB column-family manifests")
        .into_iter()
        .flat_map(|manifest| {
            CephRocksdbRepo::new(source_conn)
                .find_column_families(&manifest.inventory_id)
                .expect("load RocksDB column families")
        })
        .filter(|family| !family.dropped && family.comparator_name == "leveldb.BytewiseComparator")
        .map(|family| (family.column_family_id, family.name))
        .collect::<Vec<_>>();
    families.sort_by_key(|(id, _)| *id);
    families
}

fn assert_bluefs_replay(
    source_conn: &(impl SourceReadAccess + ?Sized),
    inventory_id: &str,
    oracle: &BluestoreOracle,
) {
    let replay_record = CephBluefsReplayRepo::new(source_conn)
        .find_replay(inventory_id)
        .expect("query BlueFS replay summary")
        .expect("BlueFS replay summary");
    let replay = (
        replay_record.inventory_id,
        replay_record.transaction_count,
        replay_record.first_sequence,
        replay_record.final_sequence,
        replay_record.logical_bytes,
        replay_record.stop_reason,
    );
    assert_eq!(replay.1, 4);
    assert_eq!(replay.2, 1);
    assert_eq!(replay.3, oracle.final_sequence);
    assert_eq!(replay.4, 0x22_000);
    assert_eq!(replay.5, "invalidTail");
    let directories = CephBluefsReplayRepo::new(source_conn)
        .find_directories(&replay.0)
        .expect("load BlueFS directory paths")
        .into_iter()
        .map(|directory| directory.path)
        .collect::<Vec<_>>();
    assert_eq!(
        directories,
        vec![
            "ALLOCATOR_NCB_DIR".to_string(),
            "db".to_string(),
            "db.slow".to_string(),
            "db.wal".to_string(),
            "sharding".to_string(),
        ]
    );
    let files = CephBluefsReplayRepo::new(source_conn)
        .find_files(&replay.0)
        .expect("load BlueFS file paths")
        .into_iter()
        .map(|file| file.path)
        .collect::<Vec<_>>();
    assert_eq!(files.len(), oracle.file_count);
    assert!(files.iter().any(|path| path == "db/CURRENT"));
    assert!(files.iter().any(|path| path == oracle.manifest_path));
    assert!(files.iter().any(|path| path == oracle.wal_path));
    let sst_path = files
        .iter()
        .find(|path| path.ends_with(".sst"))
        .expect("BlueFS replay must contain an SST file");
    for path in [
        "db/CURRENT",
        oracle.manifest_path,
        oracle.wal_path,
        sst_path,
    ] {
        let extent_count = CephBluefsReplayRepo::new(source_conn)
            .find_file_extents(&replay.0, path)
            .expect("count representative BlueFS file extents")
            .len();
        assert!(extent_count > 0, "BlueFS file {path} must retain extents");
    }
}

fn bluestore_oracle(source: &DataSource) -> BluestoreOracle {
    let file_name = source
        .source_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match file_name.as_str() {
        "server01-disk02.e01" => BluestoreOracle {
            osd_id: 0,
            osd_uuid: "9630c2a5-650a-4395-a47a-ec496515bd61",
            selected_epoch: 23,
            ceph_fsid: PVE_CLUSTER_FSID,
            bluefs_uuid: "394d12df-4023-44dc-b4c5-10b5e5dd48f4",
            crc32c: 0x1b31_b14c,
            extent_offset: 353_427_456,
            final_sequence: 186_890,
            file_count: 44,
            manifest_path: "db/MANIFEST-000143",
            wal_path: "db.wal/000142.log",
            rocksdb_identity: "318c61d3-7d8b-497a-b02a-d3683123595d",
            manifest_file_number: 143,
            manifest_file_size: 7280,
            rocksdb_live_sst_count: 35,
            rocksdb_next_file_number: 148,
            rocksdb_last_sequence: 1_077_117,
            rocksdb_log_number: 127,
            rocksdb_sst_data_block_count: 9_994,
            rocksdb_sst_entry_count: 159_439,
            rocksdb_wal_number: 142,
            rocksdb_wal_file_size: 3_921_274,
            rocksdb_wal_record_count: 3_710,
            rocksdb_wal_empty_batch_count: 1_107,
            rocksdb_wal_mutation_count: 9_338,
            rocksdb_wal_payload_bytes: 3_894_471,
            rocksdb_wal_first_sequence: 1_077_118,
            rocksdb_wal_last_sequence: 1_086_455,
            rocksdb_latest_state_sha256:
                "b4f31e224ff485b29b1b3ac7c21e079344250bf37a954b304d43294b1da22eed",
            semantic: BluestoreSemanticOracle {
                semantic_sha256: "794ab1ea6632d809bac456d9cd5e5e54c3a46b93977d2224f98c0d564a46c73b",
                collection_count: 34,
                object_count: 2924,
                blob_count: 116_135,
                onode_shard_count: 18_971,
                logical_extent_count: 116_487,
                physical_extent_count: 134_148,
                checksum_chunk_count: 1_839_658,
                shared_blob_count: 23_316,
                shared_ref_extent_count: 27_897,
            },
            representative_sst: Some(RepresentativeSstOracle {
                file_number: 146,
                data_block_count: 148,
                entry_count: 23_364,
                deletion_count: 0,
                raw_key_size: 420_609,
                raw_value_size: 298_145,
                data_size: 245_834,
                index_size: 3_106,
                filter_size: 58_437,
            }),
        },
        "server02-disk02.e01" => BluestoreOracle {
            osd_id: 1,
            osd_uuid: "de8554de-f932-448d-be2c-0474df6c16c5",
            selected_epoch: 21,
            ceph_fsid: PVE_CLUSTER_FSID,
            bluefs_uuid: "e1b8a63e-3c93-4743-8232-b236b82fec83",
            crc32c: 0x17d5_c472,
            extent_offset: 352_542_720,
            final_sequence: 185_969,
            file_count: 49,
            manifest_path: "db/MANIFEST-000121",
            wal_path: "db.wal/000120.log",
            rocksdb_identity: "15f9cf98-cb4f-4d78-9d94-ae6235eb075b",
            manifest_file_number: 121,
            manifest_file_size: 8321,
            rocksdb_live_sst_count: 40,
            rocksdb_next_file_number: 126,
            rocksdb_last_sequence: 1_052_658,
            rocksdb_log_number: 105,
            rocksdb_sst_data_block_count: 10_152,
            rocksdb_sst_entry_count: 160_791,
            rocksdb_wal_number: 120,
            rocksdb_wal_file_size: 4_142_839,
            rocksdb_wal_record_count: 3_782,
            rocksdb_wal_empty_batch_count: 1_084,
            rocksdb_wal_mutation_count: 9_644,
            rocksdb_wal_payload_bytes: 4_115_489,
            rocksdb_wal_first_sequence: 1_052_659,
            rocksdb_wal_last_sequence: 1_062_302,
            rocksdb_latest_state_sha256:
                "0cf9b7ead1e5953fa84f1c57a16be4f1a2d5fd4713d2ed1ad20cf8cf9d320880",
            semantic: BluestoreSemanticOracle {
                semantic_sha256: "441e1a48ec5ca51e5ff2caa94eac106d283d9375bbbc08d841196eb84fbe78e9",
                collection_count: 34,
                object_count: 2927,
                blob_count: 116_135,
                onode_shard_count: 18_970,
                logical_extent_count: 116_487,
                physical_extent_count: 134_154,
                checksum_chunk_count: 1_839_666,
                shared_blob_count: 23_316,
                shared_ref_extent_count: 27_900,
            },
            representative_sst: None,
        },
        "server03-disk02.e01" => BluestoreOracle {
            osd_id: 2,
            osd_uuid: "cd6f9b5c-37d5-4dc0-8588-9669d156b02c",
            selected_epoch: 22,
            ceph_fsid: PVE_CLUSTER_FSID,
            bluefs_uuid: "d8f0162e-aefe-4397-ad64-16b28af988a1",
            crc32c: 0x7838_a645,
            extent_offset: 156_147_712,
            final_sequence: 185_678,
            file_count: 42,
            manifest_path: "db/MANIFEST-000128",
            wal_path: "db.wal/000127.log",
            rocksdb_identity: "8024bc80-69cc-4adc-9f00-364b295f5312",
            manifest_file_number: 128,
            manifest_file_size: 6662,
            rocksdb_live_sst_count: 33,
            rocksdb_next_file_number: 132,
            rocksdb_last_sequence: 1_061_239,
            rocksdb_log_number: 110,
            rocksdb_sst_data_block_count: 9_954,
            rocksdb_sst_entry_count: 158_744,
            rocksdb_wal_number: 127,
            rocksdb_wal_file_size: 4_145_432,
            rocksdb_wal_record_count: 3_812,
            rocksdb_wal_empty_batch_count: 1_112,
            rocksdb_wal_mutation_count: 9_644,
            rocksdb_wal_payload_bytes: 4_117_873,
            rocksdb_wal_first_sequence: 1_061_240,
            rocksdb_wal_last_sequence: 1_070_883,
            rocksdb_latest_state_sha256:
                "32d7af9d9eda6ca168cb9a85a7b17a36c9fce012f9301b354aebb1b633bee978",
            semantic: BluestoreSemanticOracle {
                semantic_sha256: "d5eb02ba6e77a66476a2c84f010bca75ec77d870858d15e6b57681fb075028bc",
                collection_count: 34,
                object_count: 2930,
                blob_count: 116_135,
                onode_shard_count: 18_974,
                logical_extent_count: 116_487,
                physical_extent_count: 134_150,
                checksum_chunk_count: 1_839_646,
                shared_blob_count: 23_316,
                shared_ref_extent_count: 27_911,
            },
            representative_sst: None,
        },
        _ => panic!(
            "missing exact BlueStore oracle for {}",
            source.source_path.display()
        ),
    }
}

fn is_host_disk(path: &Path) -> bool {
    path.file_stem()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("-disk01"))
}
