use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use app_services::{case_service, cluster_service, source_db};
use domain::{CaseId, DataSourceKind};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    job_repo::JobRepo,
    linux_import_set_repo::LinuxImportSetRepo,
    processing_phase_repo::{DataSourceProcessingPhaseRepo, ProcessingPhaseState},
    source_revision_repo::SourceRevisionRepo,
};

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
    let job_id = {
        let conn = case.connection().expect("case connection");
        JobRepo::new(&conn)
            .create(&case.meta.id.0, "RAID collection import")
            .expect("create RAID import job")
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    eprintln!("[raid-import][stage] state=started name=browseable_import");
    let outcome = super::run_background_linux_evidence_set_import_until_browseable(
        super::BackgroundLinuxEvidenceSetImportJob {
            db_path: case.db_path(),
            case_id: case.meta.id.clone(),
            case_root: case.case_root.clone(),
            plan: plan.clone(),
            job_id: job_id.clone(),
            max_import_workers: None,
            max_analysis_workers: None,
            analysis_mode: app_services::import_analysis::ImportAnalysisMode::MetadataOnly,
        },
        None,
        cancel.clone(),
    )
    .expect("complete RAID collection import")
    .expect("browseable RAID collection");
    eprintln!(
        "[raid-import][stage] state=completed name=browseable_import elapsed_ms={} derived={}",
        started.elapsed().as_millis(),
        outcome.processing.source_ids.len()
    );
    super::complete_browseable_evidence_set_job(&outcome, None).expect("complete import job");
    let processing = Instant::now();
    eprintln!("[raid-import][stage] state=started name=derived_processing");
    super::continue_derived_source_processing(&outcome.processing, &cancel)
        .expect("complete derived RAID processing");
    eprintln!(
        "[raid-import][stage] state=completed name=derived_processing elapsed_ms={}",
        processing.elapsed().as_millis()
    );
    let conn = case.connection().expect("reopen case connection");
    super::phase_evidence::emit(&conn, &case.meta.id);
    assert_import(&conn, &case.case_root, &case.meta.id, &plan.import_set_id);
    super::assert_job_outcome(&conn, &job_id);
    super::assert_control_database_is_tree_free(&conn);
    eprintln!(
        "[raid-import][complete] elapsed_ms={} rss_mb={} peak_rss_mb={}",
        started.elapsed().as_millis(),
        app_services::import_analysis::current_rss_mb(),
        app_services::import_analysis::peak_rss_mb()
    );
}

fn assert_import(conn: &rusqlite::Connection, root: &Path, case: &CaseId, import_set: &str) {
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
        let descriptor: cluster_service::MdRaidArrayPlan =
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
        let control = source_db::open_source_db(root, &source.id).unwrap();
        let records = FileRepo::new(&control)
            .count_by_data_source(&source.id)
            .unwrap();
        let phases = DataSourceProcessingPhaseRepo::new(conn)
            .list_for_data_source(&source.id)
            .unwrap();
        assert_eq!(phases.len(), 6);
        assert!(
            phases
                .iter()
                .all(|phase| phase.state == ProcessingPhaseState::Ready),
            "{phases:?}"
        );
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
        let native = source_db::open_registered_fjall_source_read_only(root, &source.id).unwrap();
        let partitions = native
            .partition_list_by_source(
                &native.snapshot(),
                &source.id.0,
                None,
                persistence_source::fjall::ScanDirection::Forward,
                10,
            )
            .unwrap();
        assert_eq!(partitions.records.len(), 1);
        assert_eq!(partitions.records[0].filesystem.as_deref(), Some("Ext4"));
        assert_native_files(&control, case, &source.id);
        let artifacts = phases.iter().find(|phase| phase.phase == persistence_sqlite::repositories::processing_phase_repo::ProcessingPhase::Artifacts).unwrap();
        let stats: serde_json::Value = serde_json::from_str(&artifacts.stats_json).unwrap();
        assert_eq!(stats["status"], "notFound");
        assert_eq!(stats["scannedCount"], 0);
        eprintln!(
            "[raid-import][source] source={} array={} records={} phases={} artifacts={}",
            source.id.0,
            descriptor.name,
            records,
            phases.len(),
            source_db::ready_source_artifact_count(root, &source.id).unwrap()
        );
    }
    let logical = sources
        .iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(logical.len(), 1);
    let logical = logical[0];
    let phases = DataSourceProcessingPhaseRepo::new(conn)
        .list_for_data_source(&logical.id)
        .unwrap();
    assert_eq!(phases.len(), 6);
    assert!(phases
        .iter()
        .all(|phase| phase.state == ProcessingPhaseState::Ready));
    assert!(source_db::ready_source_artifact_count(root, &logical.id).unwrap() > 0);
    let summary =
        cluster_service::get_linux_evidence_set_summary(conn, root, case, import_set).unwrap();
    assert_eq!(summary.state, "ready");
    assert_eq!(summary.member_count, 4);
    assert_eq!(summary.ready_count, 4);
    assert_eq!(summary.failed_count, 0);
}

fn assert_native_files(conn: &rusqlite::Connection, case: &CaseId, source: &domain::DataSourceId) {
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
            app_services::file_service::open_file_content_by_id(conn, &entry.id).unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(hex::encode(Sha256::digest(&bytes)), sha256, "{path}");
        let header = app_services::file_service::FileHeaderReadCache::new(case.0.clone())
            .read_file_header_by_id(conn, &entry.id, 64)
            .unwrap();
        assert_eq!(header, bytes[..bytes.len().min(64)]);
    }
}
