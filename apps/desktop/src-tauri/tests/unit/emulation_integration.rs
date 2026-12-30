use crate::emulation_registry::{EmulationGuestPhase, EmulationRegistry, EmulationState};
use app_services::cases as case_service;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseReadSession;
use source_reconstruction::cluster_service;
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant},
};
use tracing_subscriber::util::SubscriberInitExt;

use crate::tests::unified_import;

#[test]
#[ignore = "requires FORENSICS_DERIVED_BOOT_E01, FORENSICS_VALIDATE_VM, Dokany and VMware"]
fn linux_lv_uses_parent_boot_media_and_releases_it_when_the_parent_is_retired() {
    let _logging = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .set_default();
    assert_eq!(std::env::var("FORENSICS_VALIDATE_VM").as_deref(), Ok("1"));
    let image = PathBuf::from(
        std::env::var_os("FORENSICS_DERIVED_BOOT_E01").expect("explicit Linux image"),
    );
    let output =
        PathBuf::from(std::env::var_os("FORENSICS_VM_OUTPUT").expect("explicit output directory"));
    std::fs::create_dir_all(&output).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let case = case_service::create_case(&output, "Derived Linux boot", None).unwrap();
    let mut conn = case.write_session().unwrap();
    let set_id = uuid::Uuid::new_v4().to_string();
    let selection = cluster_service::LinuxEvidenceSetImportPlan {
        import_set_id: set_id.clone(),
        import_set_name: "Linux boot member".into(),
        root_path: image.parent().unwrap().to_path_buf(),
        manifest_rel_path: format!("import-sets/{set_id}/import-set-manifest.json"),
        members: vec![cluster_service::LinuxEvidenceSetMemberPlan {
            member_index: 0,
            source_path: image.clone(),
            source_name: "Linux boot disk".into(),
            source_kind: domain::DataSourceKind::E01,
        }],
        skipped_entries: Vec::new(),
    };
    cluster_service::register_linux_evidence_set_import(&*conn, &case.meta.id, &selection).unwrap();
    cluster_service::write_linux_evidence_set_manifest(&case.case_root, &selection).unwrap();
    let start = Instant::now();
    eprintln!("phase=prepare-collection");
    let collection = selection.prepare_shared_sources(&cancel).unwrap();
    eprintln!("phase=prepare-collection elapsed={:?}", start.elapsed());
    let config = selection
        .member_import_configs_from_plan(collection.clone())
        .unwrap()
        .remove(0);
    let job = JobRepo::new(&*conn)
        .create(&case.meta.id.0, "Linux boot member")
        .unwrap();
    unified_import::execute(
        &mut conn,
        &case.meta.id,
        &case.case_root,
        config,
        &job,
        unified_import::ImportSettings {
            cancel: &cancel,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
            capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
        },
    )
    .unwrap();
    eprintln!("phase=import-parent elapsed={:?}", start.elapsed());
    let parent = DataSourceRepo::new(&*conn)
        .find_by_case(&case.meta.id)
        .unwrap()
        .remove(0);
    let plans =
        evidence_access::storage_pools::discover_volumes_from_collection(&collection, &cancel)
            .unwrap();
    eprintln!("phase=discover-volumes elapsed={:?}", start.elapsed());
    let plan = plans
        .iter()
        .find(|plan| plan.lv_name == "root")
        .expect("native root LV");
    let revision = SourceRevisionRepo::new(&*conn)
        .current(&case.meta.id.0, &parent.id.0)
        .unwrap()
        .0;
    let source = source_reconstruction::storage::materialize_lvm_volume_with_guard(
        &mut conn,
        &case.case_root,
        &case.meta.id,
        plan,
        &[revision],
        &std::sync::atomic::AtomicBool::new(false),
        None,
        None,
    )
    .unwrap();
    eprintln!("phase=materialize-lv elapsed={:?}", start.elapsed());
    complete_source_search(&*conn, &case.case_root, &case.meta.id, &source.id);
    eprintln!("phase=search-projection elapsed={:?}", start.elapsed());
    drop(conn);
    let mut reader = CaseReadSession::open(&case.db_path()).unwrap();
    validate_vm(&case, &mut reader, &source.id, &parent.id, &output);
}

#[test]
#[ignore = "requires explicit FORENSICS_DERIVED_BOOT_CASE, FORENSICS_VALIDATE_VM, Dokany and VMware"]
fn retained_linux_lv_uses_current_parent_media_and_releases_the_session() {
    let _logging = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .set_default();
    assert_eq!(std::env::var("FORENSICS_VALIDATE_VM").as_deref(), Ok("1"));
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_DERIVED_BOOT_CASE").expect("explicit derived Linux case"),
    );
    let output =
        PathBuf::from(std::env::var_os("FORENSICS_VM_OUTPUT").expect("explicit output directory"));
    std::fs::create_dir_all(&output).unwrap();
    let metadata: domain::CaseMeta =
        serde_json::from_slice(&std::fs::read(root.join("case.json")).unwrap()).unwrap();
    {
        let conn = CaseReadSession::open(&root.join("app.db")).unwrap();
        for source in DataSourceRepo::new(&conn)
            .find_by_case(&metadata.id)
            .unwrap()
            .into_iter()
            .filter(|source| source.kind == domain::DataSourceKind::LvmLogicalVolume)
        {
            complete_source_search(&conn, &root, &metadata.id, &source.id);
        }
    }
    let case = case_service::open_case(&root).unwrap();
    let mut conn = CaseReadSession::open(&case.db_path()).unwrap();
    let source = DataSourceRepo::new(&conn)
        .find_by_case(&case.meta.id)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == domain::DataSourceKind::LvmLogicalVolume)
        .find(|source| {
            evidence_access::storage_pools::read_lvm_descriptor(&source.source_path)
                .unwrap()
                .lv_name
                == "root"
        })
        .expect("published Linux root source");
    let parents = SourceRevisionRepo::new(&conn)
        .inputs(&case.meta.id.0, &source.id.0)
        .unwrap();
    assert_eq!(parents.len(), 1);
    validate_vm(
        &case,
        &mut conn,
        &source.id,
        &domain::DataSourceId(parents[0].source_id.clone()),
        &output,
    );
}

fn complete_source_search(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case: &domain::CaseId,
    source: &domain::DataSourceId,
) {
    assert_eq!(DataSourceRepo::new(conn).case_id(source).unwrap(), *case);
    let native = persistence_source::runtime::open_source_read_only(root, &source.0).unwrap();
    if native
        .search_projection_marker(&native.snapshot(), &source.0)
        .unwrap()
        .is_some()
    {
        return;
    }
    drop(native);
    let stats = import_core::processing::run_search_index_phase(
        import_core::processing::SearchIndexPhaseOptions {
            scope: source_kernel::source_runtime::acquire_published_scope(
                root,
                &persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
                    .current(&case.0, &source.0)
                    .unwrap()
                    .0,
            )
            .unwrap(),
            publication_lease: None,
            case_root: root.to_path_buf(),
            db_path: persistence_source::control::registered_source_db_path(conn, root, source)
                .unwrap(),
            data_source_id: source.clone(),
            platform: domain::DataSourcePlatform::Linux,
            index_dir: persistence_source::control::registered_source_index_dir(conn, root, source)
                .unwrap(),
            cancel_token: Arc::new(AtomicBool::new(false)),
        },
    )
    .unwrap();
    assert_eq!(stats.failed_count, 0);
}

fn validate_vm(
    case: &source_kernel::source_db::ActiveCase,
    conn: &mut CaseReadSession,
    source: &domain::DataSourceId,
    parent: &domain::DataSourceId,
    output: &std::path::Path,
) {
    let start = Instant::now();
    let preflight = emulation_services::emulation_plan::EmulationService::new(
        conn,
        &case.case_root,
        &case.meta.id,
    )
    .preflight(source)
    .unwrap()
    .preflight;
    std::fs::write(
        output.join("preflight.json"),
        serde_json::to_vec_pretty(&preflight).unwrap(),
    )
    .unwrap();
    eprintln!("phase=preflight elapsed={:?}", start.elapsed());
    assert!(
        preflight.media_plan.as_ref().unwrap().blockers.is_empty(),
        "{preflight:?}"
    );
    let registry = EmulationRegistry::default();
    let prepared = registry
        .prepare_session(
            conn,
            &case.case_root,
            &case.meta.id,
            source,
            None,
            Default::default(),
        )
        .unwrap();
    eprintln!("phase=prepare-media elapsed={:?}", start.elapsed());
    let workspace = case
        .case_root
        .join("emulation")
        .join(prepared.session_id.strip_prefix("emulation-").unwrap());
    assert!(workspace.join("media-0/disk.vmdk").is_file());
    assert!(!workspace.join("media-1").exists());
    let vmx = workspace.join("machine.vmx");
    std::fs::copy(&vmx, output.join("machine.vmx")).unwrap();
    std::fs::write(
        output.join("session-path.txt"),
        vmx.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let launch = registry.launch(&prepared.session_id);
    if let Err(error) = launch {
        let _ = registry.release(&prepared.session_id);
        panic!("derived Linux launch failed: {error}");
    }
    eprintln!("phase=launch elapsed={:?}", start.elapsed());
    let deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(1));
        registry.status(&prepared.session_id).unwrap();
    }
    let observed_phase = registry.status(&prepared.session_id).unwrap().guest_phase;
    let log = vmx.parent().unwrap().join("vmware.log");
    if log.is_file() {
        std::fs::copy(log, output.join("vmware.log")).unwrap();
    }
    registry.cleanup_source(&case.meta.id.0, &parent.0).unwrap();
    assert_eq!(
        registry.status(&prepared.session_id).unwrap().state,
        EmulationState::Released
    );
    assert!(!vmx.parent().unwrap().exists());
    assert_eq!(observed_phase, EmulationGuestPhase::FilesystemMounted);
    eprintln!("phase=release elapsed={:?}", start.elapsed());
    eprintln!("derived Linux media prepared, started and released through the parent dependency");
}
