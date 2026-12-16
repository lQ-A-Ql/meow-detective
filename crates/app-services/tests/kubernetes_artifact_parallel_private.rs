use analysis_core::analysis_service;
use domain::DataSourceKind;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_db;
use source_reconstruction::cluster_service;
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
#[path = "support/kubernetes_import_log.rs"]
#[allow(dead_code)]
mod kubernetes_import_log;

#[test]
#[ignore = "requires FORENSICS_K8S_RETAINED_CASE_ROOT with four completed root LV catalogs"]
fn retained_kubernetes_artifacts_publish_complete_results_and_reuse_parallel_checkpoints() {
    kubernetes_import_log::init();
    let root =
        PathBuf::from(std::env::var_os("FORENSICS_K8S_RETAINED_CASE_ROOT").expect("retained case"));
    let mut conn =
        persistence_sqlite::CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
    let case = domain::CaseId(
        persistence_sqlite::repositories::case_repo::CaseRepo::new(&conn)
            .list_all()
            .unwrap()
            .first()
            .expect("retained case")
            .id
            .0
            .clone(),
    );
    let sources = DataSourceRepo::new(&conn)
        .find_by_case(&case)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(sources.len(), 4);
    for source in sources {
        let before = source_db::ready_source_artifact_count(&root, &source.id).unwrap();
        let output = kubernetes_import_log::timed_stage("reanalyze_artifacts", || {
            let mut prepared =
                bound_analysis::PreparedAnalysis::new(&mut conn, &root, &case, &source.id).unwrap();
            let baseline = prepared.baseline().unwrap();
            analysis_service::run_bound_analysis(
                &mut prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxArtifacts"],
                    runtime: &analysis_service::AnalysisSourceReadRuntime::default(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    run_id: "kubernetes-artifact-analysis",
                    browser_password: None,
                },
                |_| {},
            )
            .unwrap()
        });
        assert_eq!(
            output.retryable_failure_count, 0,
            "{:?}",
            output.dto.warnings
        );
        assert!(output.dto.scanned_count > 0);
        confirmed_analysis::artifacts(
            &mut conn,
            &root,
            &case,
            &source.id,
            &Arc::new(AtomicBool::new(false)),
        );
        let after = source_db::ready_source_artifact_count(&root, &source.id).unwrap();
        let published = artifact_inventory(&conn, &root, &source.id);
        assert_eq!(published.0, after);
        let repeated = kubernetes_import_log::timed_stage("reuse_artifact_checkpoints", || {
            let mut prepared =
                bound_analysis::PreparedAnalysis::new(&mut conn, &root, &case, &source.id).unwrap();
            let baseline = prepared.baseline().unwrap();
            assert!(baseline.reference().is_some());
            analysis_service::run_bound_analysis(
                &mut prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["LinuxArtifacts"],
                    runtime: &analysis_service::AnalysisSourceReadRuntime::default(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    run_id: "kubernetes-artifact-replay",
                    browser_password: None,
                },
                |_| {},
            )
            .unwrap()
        });
        assert_eq!(repeated.retryable_failure_count, 0);
        assert_eq!(
            repeated.dto.checkpoint_hit_count,
            repeated.dto.scanned_count
        );
        assert_eq!(artifact_inventory(&conn, &root, &source.id), published);
        let facts = cluster_service::collect_linux_evidence_facts(&conn, &root, &case, &source.id);
        if matches!(
            facts.hostname.as_deref(),
            Some("master" | "node1" | "node2")
        ) {
            assert!(
                facts.services.iter().any(|service| service == "kubelet"),
                "{facts:?}"
            );
        }
        eprintln!("[k8s-import][artifacts] source={} scanned={} checkpoint_hits={} artifacts_before={} artifacts_after={} discovery_ms={} processing_ms={} work={}",
            source.id.0, output.dto.scanned_count, output.dto.checkpoint_hit_count, before, after,
            output.discovery_elapsed_ms, output.processing_elapsed_ms, serde_json::to_string(&output.work_metrics).unwrap());
    }
}

fn artifact_inventory(
    case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    source: &domain::DataSourceId,
) -> (u64, String) {
    let control =
        persistence_source::SourceReadSession::open_registered(case, root, source).unwrap();
    let mut digest = Sha256::new();
    let mut count = 0;
    persistence_source::repositories::artifact_repo::ArtifactRepo::new(&control)
        .visit_by_family(None, |artifact| {
            let bytes = serde_json::to_vec(&artifact).unwrap();
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
            count += 1;
            Ok(())
        })
        .unwrap();
    (count, hex::encode(digest.finalize()))
}
