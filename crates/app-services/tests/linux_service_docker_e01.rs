//! Opt-in service/Docker acceptance and Release timing against real Linux E01 evidence.
use analysis_core::analysis_service::{self, AnalysisSourceReadRuntime};
use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{CaseId, DataSourceId};
use evidence_access::file_service;
use import_core::import_analysis::ImportAnalysisMode;
use import_core::native_catalog_service::ImportProfiler;
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

#[path = "support/linux_service_docker_acceptance.rs"]
mod acceptance;
#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

#[test]
#[ignore = "requires FORENSICS_LINUX_SERVICE_E01 and FORENSICS_LINUX_SERVICE_OUTPUT real evidence paths"]
fn linux_e01_service_docker_acceptance_and_performance() {
    let fixture = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_LINUX_SERVICE_E01").expect("set FORENSICS_LINUX_SERVICE_E01"),
    );
    let output = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_LINUX_SERVICE_OUTPUT")
            .expect("set FORENSICS_LINUX_SERVICE_OUTPUT"),
    );
    assert!(fixture.is_file(), "E01 fixture must exist");
    assert!(
        !output.exists(),
        "each acceptance run needs a new output directory"
    );
    std::fs::create_dir_all(&output).unwrap();
    let original = std::fs::metadata(&fixture).unwrap();
    let reused_case = std::env::var_os("FORENSICS_LINUX_SERVICE_CASE_ROOT");
    let active = match reused_case.as_ref() {
        Some(root) => app_services::case_service::open_case(Path::new(root)).unwrap(),
        None => {
            app_services::case_service::create_case(&output, "linux-services-docker", None).unwrap()
        }
    };
    let config = import_core::import_precheck::prepare_import_source_config_from_path(
        fixture.to_str().unwrap(),
        domain::DataSourcePlatform::Linux,
    )
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let profiler = ImportProfiler::default();
    let sink = Arc::new(acceptance::ProgressSink::default());
    let capabilities = StructureRunCapabilityPort::ordinary()
        .with_import_events(sink.clone())
        .with_import_profiler(profiler.clone());
    let import_started = Instant::now();
    let source_id = active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            if reused_case.is_some() {
                let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
                assert_eq!(sources.len(), 1);
                assert_eq!(
                    sources[0].source_path.canonicalize().unwrap(),
                    fixture.canonicalize().unwrap()
                );
                eprintln!("ACCEPTANCE_PHASE reusing retained metadata catalog");
                return Ok(sources[0].id.clone());
            }
            let job = JobRepo::new(connection)
                .create(&active.meta.id.0, "Linux service sample acceptance")?;
            eprintln!(
                "ACCEPTANCE_PHASE import started sample={}",
                fixture.file_name().unwrap().to_string_lossy()
            );
            let outcome = unified_import::execute_terminal(
                connection,
                &active.meta.id,
                &active.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &capabilities,
                },
            );
            acceptance::write_json(
                &output.join("import-profile.json"),
                &serde_json::to_value(profiler.report()).unwrap(),
            );
            outcome?;
            let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
            assert_eq!(sources.len(), 1);
            Ok(sources[0].id.clone())
        })
        .unwrap();
    let import_ms = reused_case
        .is_none()
        .then(|| import_started.elapsed().as_secs_f64() * 1000.0);
    eprintln!(
        "ACCEPTANCE_PHASE import completed elapsed_ms={import_ms:?} source={}",
        source_id.0
    );
    active.with_write(|connection| -> persistence_sqlite::DbResult<_> {
        let mut source = persistence_source::SourceWriteSession::open_registered(connection, &active.case_root, &source_id)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        acceptance::write_json(&output.join("catalog.json"), &acceptance::catalog(&source));
        if std::env::var_os("FORENSICS_LINUX_SERVICE_DUMP_CONTAINERD").is_some() {
            dump_containerd_input(connection, &source, &active.case_root, &active.meta.id, &source_id, &output);
        }
        let mut trials = Vec::new();
        let mut expected_digest = std::env::var("FORENSICS_LINUX_SERVICE_EXPECTED_DIGEST").ok();
        for trial in 0..=5 {
            persistence_sqlite::test_fixtures::app_services::support::reset_artifacts_capability_for_analysis_trial(&*connection, &active.meta.id.0, &source_id.0)?;
            persistence_source::test_fixtures::app_services::support::reset_analysis_trial(&mut source)?;
            let started = Instant::now();
            let runtime = AnalysisSourceReadRuntime::default();
            let counters = acceptance::process_counters();
            let mut prepared = bound_analysis::PreparedAnalysis::new(
                connection, &active.case_root, &active.meta.id, &source_id,
            ).unwrap();
            let baseline = prepared.baseline().unwrap();
            let run = analysis_service::run_bound_analysis(
                &mut prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxSystemConfig"],
                    runtime: &runtime,
                    cancel: cancel.clone(),
                    run_id: "linux-service-acceptance",
                    browser_password: None,
                },
                |progress| sink.analysis(&progress),
            ).map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?.dto;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let read_transfer_bytes = acceptance::process_counters().0.saturating_sub(counters.0);
            let digest = acceptance::artifact_digest(&source);
            if let Some(expected) = &expected_digest { assert_eq!(&digest, expected, "repeated extraction must preserve output"); }
            expected_digest = Some(digest.clone());
            assert!(run.scanned_count > 0);
            assert_eq!(run.checkpoint_hit_count, 0, "fresh runs must perform extraction");
            let record = json!({
                "trial":trial,"warmup":trial==0,"elapsedMs":elapsed_ms,
                "scannedCount":run.scanned_count,"artifactCount":run.artifact_count,
                "warningCount":run.warnings.len(),"outputSha256":digest,
                "processReadTransferBytes":read_transfer_bytes,
                "peakRssMiB":source_kernel::runtime_resources::peak_rss_mb(),
            });
            acceptance::write_json(&output.join(format!("extraction-{trial}.json")), &json!({"measurement":record,"run":run}));
            eprintln!("ACCEPTANCE_EXTRACTION {record}");
            trials.push(record);
        }
        confirmed_analysis::artifacts(
            connection, &active.case_root, &active.meta.id, &source_id, &cancel,
        );
        let receipt = analysis_service::current_artifacts_receipt(
            connection,
            &active.meta.id,
            &source_id,
        )
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        let verified = verify_views(
            connection,
            &active.case_root,
            &active.meta.id,
            &source_id,
            &receipt,
        );
        let confirmed_digest = acceptance::artifact_digest(&source);
        let replay_started = Instant::now();
        let mut prepared = bound_analysis::PreparedAnalysis::new(
            connection, &active.case_root, &active.meta.id, &source_id,
        ).unwrap();
        let baseline = prepared.baseline().unwrap();
        assert!(baseline.reference().is_some());
        let replay = analysis_service::run_bound_analysis(
            &mut prepared.input().unwrap(),
            analysis_service::AnalysisRequest {
                baseline: &baseline,
                categories: &["LinuxSystemConfig"],
                runtime: &AnalysisSourceReadRuntime::default(),
                cancel: cancel.clone(),
                run_id: "linux-service-replay",
                browser_password: None,
            },
            |_| {},
        ).map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?.dto;
        let replay_ms = replay_started.elapsed().as_secs_f64()*1000.0;
        assert_eq!(acceptance::artifact_digest(&source), confirmed_digest);
        assert!(replay.checkpoint_hit_count > 0);
        assert!(source_kernel::runtime_resources::peak_rss_mb() < 2048);
        let summary = json!({
            "sample":fixture.file_name().unwrap().to_string_lossy(),"caseRoot":active.case_root,
            "sourceId":source_id.0,"release":!cfg!(debug_assertions),
            "importElapsedMs":import_ms,"trials":trials,"verified":verified,
            "replayElapsedMs":replay_ms,
            "replayCheckpointHits":replay.checkpoint_hit_count,
            "peakRssMiB":source_kernel::runtime_resources::peak_rss_mb(),
            "scope":"metadata-only production import; LinuxSystemConfig extraction; source-scoped summaries and service text preview",
            "observationLimits":["OS transfer counters include cached IO","import timing is one observation; extraction has one warmup and five measurements","RSS peak covers the test process lifetime including import"],
        });
        acceptance::write_json(&output.join("summary.json"), &summary);
        eprintln!("ACCEPTANCE_RESULT {summary}");
        Ok(())
    }).unwrap();
    let after = std::fs::metadata(&fixture).unwrap();
    assert_eq!(original.len(), after.len());
    assert_eq!(original.modified().unwrap(), after.modified().unwrap());
}

fn dump_containerd_input(
    case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &(impl persistence_source::SourceReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    output: &Path,
) {
    let mut entries = Vec::new();
    persistence_source::repositories::file_repo::FileRepo::new(source)
        .visit_all(Some(&source_id.0), |entry| {
            if entry
                .path
                .contains("io.containerd.metadata.v1.bolt/meta.db")
            {
                entries.push(entry);
            }
            Ok(())
        })
        .unwrap();
    for (index, entry) in entries.into_iter().enumerate() {
        assert!(entry.size.unwrap() <= 32 * 1024 * 1024);
        let path = output.join(format!("containerd-{index}.db"));
        let id = format!("ds:{}:{}", source_id.0, entry.id.0);
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < entry.size.unwrap() {
            let count = (entry.size.unwrap() - bytes.len() as u64).min(1024 * 1024) as u32;
            let part = file_service::read_preview_bytes_for_source_case(
                case,
                root,
                case_id,
                &id,
                bytes.len() as u64,
                count,
            )
            .unwrap();
            assert!(!part.is_empty());
            bytes.extend(part);
        }
        assert_eq!(bytes.len() as u64, entry.size.unwrap());
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap();
        use std::io::Write;
        file.write_all(&bytes).unwrap();
        drop(file);
        let full_path = output.join(format!("containerd-{index}.full.db"));
        file_service::extract_file_to_destination_for_case(
            case,
            root,
            case_id,
            &file_service::get_file_metadata_for_case(case, root, case_id, &id)
                .unwrap()
                .evidence_ref,
            &full_path,
            false,
        )
        .unwrap();
        assert_eq!(std::fs::read(full_path).unwrap(), bytes);
    }
}

fn verify_views(
    case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    receipt: &domain::evidence_lineage::ReceiptRef,
) -> Value {
    let mut offset = 0;
    let mut services = Vec::new();
    let mut containers = Vec::new();
    let mut images = Vec::new();
    loop {
        let summary = analysis_service::get_source_linux_summary(
            case, root, case_id, source_id, receipt, offset, 200,
        )
        .unwrap();
        for row in &summary.system_configs {
            match row.config_kind.as_str() {
                "systemdServiceUnit"
                    if row
                        .name
                        .as_deref()
                        .is_some_and(|name| name.ends_with(".service")) =>
                {
                    services.push(row.clone())
                }
                "dockerContainer" => containers.push(row.clone()),
                "dockerImage" => images.push(row.clone()),
                _ => {}
            }
        }
        offset += summary.system_configs.len() as u64;
        if offset >= summary.system_config_count {
            break;
        }
        assert!(
            !summary.system_configs.is_empty(),
            "summary paging must make progress"
        );
    }
    assert!(
        !services.is_empty(),
        "real Linux sample must expose configured services"
    );
    let unit = services
        .iter()
        .find(|unit| !unit.exec_start.is_empty() && unit.unit_file.is_some())
        .expect("service with parsed ExecStart");
    let unit_ref = unit.evidence_ref.as_ref().expect("service evidenceRef");
    let unit_file_id = format!("ds:{}:{}", source_id.0, unit_ref.local_id().unwrap());
    let preview_started = Instant::now();
    let preview = file_service::text_preview_for_source_case(
        case,
        root,
        case_id,
        &unit_file_id,
        Some(1024 * 1024),
    )
    .unwrap();
    let preview_ms = preview_started.elapsed().as_secs_f64() * 1000.0;
    assert!(preview.content.contains("[Service]"));
    assert!(preview.content.contains("ExecStart="));
    let source_connection =
        persistence_source::SourceReadSession::open_registered(case, root, source_id).unwrap();
    let mut raw_containers = 0;
    let mut raw_images = 0;
    let mut containerd_stores = 0;
    let mut enablement_links = 0;
    persistence_source::repositories::file_repo::FileRepo::new(&source_connection)
        .visit_all(Some(&source_id.0), |entry| {
            let path = format!("/{}", entry.path.trim_start_matches('/'));
            if path.contains("/var/lib/docker/containers/") && path.ends_with("/config.v2.json") {
                raw_containers += 1;
            }
            if path.contains("/var/lib/docker/image/") && path.ends_with("/repositories.json") {
                raw_images += 1;
            }
            if path.ends_with("/io.containerd.metadata.v1.bolt/meta.db") {
                containerd_stores += 1;
            }
            let enablement_path = path.starts_with("/etc/systemd/system/")
                && (path.contains(".wants/") || path.contains(".requires/"))
                && path.ends_with(".service");
            if enablement_path
                && entry
                    .unix_mode
                    .is_some_and(|mode| mode & 0o170000 == 0o120000)
            {
                enablement_links += 1;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        containers.len() as u64,
        raw_containers,
        "every container metadata file must reach the summary"
    );
    if raw_images > 0 || containerd_stores > 0 {
        assert!(
            !images.is_empty(),
            "real image repositories must reach the summary"
        );
    }
    let enabled = services
        .iter()
        .filter(|row| row.enabled == Some(true))
        .count();
    if enablement_links > 0 {
        assert!(
            enabled > 0,
            "source enablement links must produce enabled services"
        );
    }
    json!({"services":services.len(),"enabledServices":enabled,"hostEnablementLinks":enablement_links,
        "containers":containers.len(),"images":images.len(),"containerMetadataFiles":raw_containers,"imageRepositoryFiles":raw_images,"containerdStores":containerd_stores,
        "servicePreview":{"fileId":unit_file_id,"path":unit.source_path,"elapsedMs":preview_ms,
        "bytes":preview.content.len(),"sha256":hex::encode(Sha256::digest(preview.content.as_bytes()))},
        "containerRows":containers,"imageRows":images})
}
