use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use app_services::cases as case_service;
use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{RunOwner, RunState},
    CaseId, DataSourceKind,
};
use persistence_source::repositories::FileRepo;
use persistence_source::SourceReadAccess;
use persistence_source::SourceReadSession;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_db;
use source_reconstruction::cluster_service;
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

#[test]
#[ignore = "requires FORENSICS_RAID_E01_ROOT private four-member RAID E01 collection"]
fn real_raid_collection_import_matches_native_md_oracles_and_finishes_processing() {
    super::init_test_tracing();
    let fixture =
        PathBuf::from(std::env::var_os("FORENSICS_RAID_E01_ROOT").expect("RAID sample root"));
    let output = PathBuf::from(
        std::env::var_os("FORENSICS_RAID_CASE_OUTPUT_ROOT").expect("RAID output root"),
    );
    let plan = cluster_service::plan_linux_evidence_set_import(&fixture, Some("raid".into()))
        .expect("plan RAID collection");
    assert_eq!(plan.members.len(), 4);
    for (index, member) in plan.members.iter().enumerate() {
        assert_eq!(
            member.source_path,
            fixture.join(format!("server{:03}.e01", index + 1))
        );
    }
    let case = case_service::create_case(&output, "raid", Some("private-regression"))
        .expect("create RAID case");
    eprintln!("[raid-import][case] root={}", case.case_root.display());
    let mut conn = case.write_session().expect("case connection");
    let job_id = JobRepo::new(&*conn)
        .create(&case.meta.id.0, "RAID collection import")
        .expect("create RAID import job");
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    eprintln!("[raid-import][stage] state=started name=structure_import");
    let run = submit_structure_import(StructureImportRequest {
        connection: &mut *conn,
        case_root: &case.case_root,
        case_id: &case.meta.id,
        job_id: &job_id,
        client_request_key: &job_id.0,
        sources: plan
            .member_import_configs()
            .expect("prepare RAID import inputs"),
        evidence_set: Some(&plan),
        max_import_workers: None,
        max_analysis_workers: None,
        analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
    })
    .expect("submit RAID collection import");
    assert!(JobRepo::new(&*conn).start(&job_id).unwrap());
    let owner = run.run.registration.owner;
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut conn,
        case_root: &case.case_root,
        active_case_id: &case.meta.id,
        owner: &owner,
        cancel: &cancel,
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .expect("execute RAID collection import");
    assert_eq!(state, RunState::Succeeded);
    publish_import_outcome(&mut conn, &case.case_root, &owner, state)
        .expect("publish RAID collection outcome");
    eprintln!(
        "[raid-import][stage] state=completed name=structure_import elapsed_ms={}",
        started.elapsed().as_millis()
    );
    super::phase_evidence::emit(&*conn, &case.meta.id, &owner);
    assert_import(
        &*conn,
        &case.case_root,
        &case.meta.id,
        &plan.import_set_id,
        &owner,
    );
    super::assert_job_outcome(&*conn, &job_id);
    super::assert_control_database_is_tree_free(&*conn);
    eprintln!(
        "[raid-import][complete] elapsed_ms={} rss_mb={} peak_rss_mb={}",
        started.elapsed().as_millis(),
        import_core::processing::current_rss_mb(),
        import_core::processing::peak_rss_mb()
    );
}

fn assert_import(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    import_set: &str,
    owner: &RunOwner,
) {
    let members = LinuxImportSetRepo::new(conn)
        .find_members(import_set)
        .expect("collection members");
    assert_eq!(members.len(), 4);
    let physical = members
        .iter()
        .map(|member| {
            assert!(
                matches!(member.import_state.as_str(), "ready" | "ready_metadata"),
                "{member:?}"
            );
            member.data_source_id.clone().expect("physical source")
        })
        .collect::<HashSet<_>>();
    let sources = DataSourceRepo::new(conn).find_by_case(case).unwrap();
    let arrays = sources
        .iter()
        .filter(|source| source.kind == DataSourceKind::MdRaid)
        .collect::<Vec<_>>();
    assert_eq!(arrays.len(), 1, "one degraded native RAID5");
    for source in arrays {
        let descriptor: evidence_access::storage_pools::MdRaidArrayPlan =
            serde_json::from_slice(&std::fs::read(&source.source_path).unwrap()).unwrap();
        let inputs = SourceRevisionRepo::new(conn)
            .inputs(&case.0, &source.id.0)
            .unwrap();
        assert!(!inputs.is_empty());
        for input in &inputs {
            assert!(physical.contains(&input.source_id));
            SourceRevisionRepo::new(conn)
                .require_current(input)
                .unwrap();
        }
        let control = SourceReadSession::open_registered(conn, root, &source.id).unwrap();
        let records = FileRepo::new(&control)
            .count_by_data_source(&source.id)
            .unwrap();
        let processing = super::runtime_evidence::processing(conn, root, owner, &source.id);
        super::runtime_evidence::assert_linux_processing(&processing);
        assert_eq!(descriptor.name, "localhost.localdomain:5");
        assert_eq!(
            hex::encode(descriptor.array_uuid),
            "128f3c5e010a93d52348ec039e575180"
        );
        assert_eq!(descriptor.level, 5);
        assert_eq!(descriptor.layout, 2);
        assert_eq!(descriptor.raid_disks, 4);
        assert_eq!(descriptor.members.len(), 3);
        assert_eq!(descriptor.chunk_sectors, 1024);
        assert_eq!(records, 243, "native TSK allocated inventory");
        let native =
            persistence_source::runtime::open_source_read_only(root, &source.id.0).unwrap();
        let partitions = native
            .partition_list_by_source(
                &native.snapshot(),
                &source.id.0,
                None,
                persistence_source::store::ScanDirection::Forward,
                10,
            )
            .unwrap();
        assert_eq!(partitions.records.len(), 1);
        assert_eq!(partitions.records[0].filesystem.as_deref(), Some("Ext4"));
        let (revision, _) = SourceRevisionRepo::new(conn)
            .current(&case.0, &source.id.0)
            .unwrap();
        let scope =
            evidence_access::source_runtime::acquire_catalog_scope(conn, root, &revision).unwrap();
        let mut headers =
            evidence_access::file_service::SourceReadSession::open_bound(root, scope).unwrap();
        assert_native_files(&control, &mut headers, &source.id);
        let stats = &processing["artifacts"]["details"];
        assert_eq!(stats["status"], "notFound");
        assert_eq!(stats["scannedCount"], 0);
        eprintln!(
            "[raid-import][source] source={} array={} records={} activities={} artifacts={}",
            source.id.0,
            descriptor.name,
            records,
            processing.len(),
            source_db::ready_source_artifact_count(root, &source.id).unwrap()
        );
    }
    let logical = sources
        .iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(logical.len(), 1);
    let logical = logical[0];
    let processing = super::runtime_evidence::processing(conn, root, owner, &logical.id);
    super::runtime_evidence::assert_linux_processing(&processing);
    assert!(source_db::ready_source_artifact_count(root, &logical.id).unwrap() > 0);
    let summary = persistence_sqlite::repositories::LinuxImportSetRepo::new(conn)
        .batch(&case.0, import_set)
        .unwrap()
        .unwrap();
    assert_eq!(summary.state, "ready");
    assert_eq!(summary.member_count, 4);
    assert_eq!(summary.ready_count, 4);
    assert_eq!(summary.failed_count, 0);
}

fn assert_native_files(
    conn: &(impl SourceReadAccess + ?Sized),
    headers: &mut evidence_access::file_service::SourceReadSession,
    source: &domain::DataSourceId,
) {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    for (path, size, sha256) in [
        (
            "auto.cnf",
            56,
            "b9945def99770fad338091ac3e912e103062993119d7bacef0a7e7b4c9728fd6",
        ),
        (
            "shopx/shopx_user.frm",
            14275,
            "40074c13da59e18e5d484e8273f95feaca372d2b221a09084ebdbee2387e01df",
        ),
        (
            "shopx/shopx_user.ibd",
            196608,
            "92962620c6a5c0791a9c08d6e6775775e067cfca05569aa97dccc6d5a3a211d1",
        ),
    ] {
        let entry = FileRepo::new(conn)
            .find_by_partition_and_path(source, 1, path)
            .unwrap()
            .unwrap();
        assert_eq!(entry.size, Some(size));
        let mut reader =
            evidence_access::file_service::open_file_content_by_id(conn, &entry.id).unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(hex::encode(Sha256::digest(&bytes)), sha256, "{path}");
        let header = headers
            .with_context(|context| context.read_file_header_by_id(&entry.id, 64))
            .unwrap();
        assert_eq!(header, bytes[..bytes.len().min(64)]);
    }
}
