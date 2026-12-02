use super::kubernetes_import_log::timed_stage;
use app_services::cluster_service;
use domain::{CaseId, DataSourceKind};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub fn process_and_verify(
    conn: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    import_set: &str,
) {
    let sources = DataSourceRepo::new(conn)
        .find_by_case(case)
        .unwrap()
        .into_iter()
        .filter(|source| source.kind == DataSourceKind::LvmLogicalVolume)
        .collect::<Vec<_>>();
    assert_eq!(sources.len(), 4, "one root LV per member");
    let mut facts = Vec::new();
    let mut boot_kernels = std::collections::BTreeMap::new();
    let mut artifacts = 0;
    for source in &sources {
        eprintln!(
            "[k8s-import][analysis] source_id={} source_name={}",
            source.id.0, source.name
        );
        let phases = persistence_sqlite::repositories::processing_phase_repo::DataSourceProcessingPhaseRepo::new(conn);
        let completed = phases.list_for_data_source(&source.id).unwrap().into_iter()
            .filter(|phase| phase.state == persistence_sqlite::repositories::processing_phase_repo::ProcessingPhaseState::Ready)
            .collect::<Vec<_>>();
        timed_stage("process_lvm_source", || {
            super::native_source_processing::execute(
                conn,
                root,
                case,
                &source.id,
                &Arc::new(AtomicBool::new(false)),
            );
        });
        let mut retained = 0;
        for previous in &completed {
            let current = phases.find(&source.id, previous.phase).unwrap().unwrap();
            if current.version == previous.version
                && current.input_fingerprint == previous.input_fingerprint
            {
                assert_eq!(
                    &current, previous,
                    "unchanged phase inputs must retain their original attempt and output"
                );
                retained += 1;
            } else {
                assert_eq!(current.state, persistence_sqlite::repositories::processing_phase_repo::ProcessingPhaseState::Ready);
                assert_ne!(current.attempt_id, previous.attempt_id);
            }
        }
        eprintln!(
            "[k8s-import][reuse] source={} retained_phase_attempts={}",
            source.id.0, retained
        );
        let root_facts = timed_stage("read_linux_facts", || {
            cluster_service::collect_linux_evidence_facts(conn, root, case, &source.id)
        });
        let revisions =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn);
        let inputs = revisions.inputs(&case.0, &source.id.0).unwrap();
        assert_eq!(inputs.len(), 1, "sample root LV has one physical parent");
        revisions.require_current(&inputs[0]).unwrap();
        let boot = timed_stage("read_parent_boot_facts", || {
            cluster_service::collect_linux_evidence_facts(
                conn,
                root,
                case,
                &domain::DataSourceId(inputs[0].source_id.clone()),
            )
        });
        eprintln!(
            "[k8s-import][boot] root_source={} parent_source={} kernel={:?}",
            source.id.0, inputs[0].source_id, boot.kernel_version
        );
        boot_kernels.insert(
            root_facts.hostname.clone().expect("root hostname"),
            boot.kernel_version,
        );
        facts.push(root_facts);
        artifacts +=
            app_services::source_db::ready_source_artifact_count(root, &source.id).unwrap();
    }
    for hostname in ["master", "node1", "node2", "localhost.localdomain"] {
        assert!(
            facts
                .iter()
                .any(|fact| fact.hostname.as_deref() == Some(hostname)),
            "missing {hostname}: {facts:?}"
        );
    }
    assert!(facts.iter().all(|fact| fact
        .operating_system
        .as_deref()
        .is_some_and(|os| os.contains("CentOS"))));
    assert!(facts
        .iter()
        .all(|fact| fact.os_version.as_deref() == Some("7")));
    let master = facts
        .iter()
        .find(|fact| fact.hostname.as_deref() == Some("master"))
        .unwrap();
    assert!(boot_kernels["master"]
        .as_deref()
        .is_some_and(|kernel| kernel.starts_with("3.10.0-1160")));
    assert!(master
        .addresses
        .iter()
        .any(|address| address == "192.168.50.80"));
    assert!(master.roles.iter().any(|role| role == "control_plane"));
    assert!(master
        .services
        .iter()
        .any(|service| service.contains("kube-apiserver")));
    assert!(!master.containers.is_empty());
    for hostname in ["node1", "node2"] {
        let worker = facts
            .iter()
            .find(|fact| fact.hostname.as_deref() == Some(hostname))
            .unwrap();
        assert!(worker.roles.iter().any(|role| role == "worker"));
        assert!(worker.services.iter().any(|service| service == "kubelet"));
        assert!(!worker.containers.is_empty());
    }
    assert!(
        artifacts > 0,
        "automatic Linux artifact analysis must publish artifacts"
    );
    timed_stage("project_source_topology", || {
        let inputs = sources
            .iter()
            .enumerate()
            .map(|(index, source)| {
                (
                    u32::try_from(index).unwrap(),
                    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                        conn,
                    )
                    .current(&case.0, &source.id.0)
                    .unwrap()
                    .0,
                )
            })
            .collect::<Vec<_>>();
        cluster_service::project_source_topology(conn, root, case, import_set, &inputs).unwrap()
    });
    let summary =
        cluster_service::get_linux_evidence_set_summary(conn, root, case, import_set).unwrap();
    assert_eq!(summary.member_count, 4);
    assert_eq!(summary.ready_count, 4);
    eprintln!("[k8s-import][complete] members=4 root_lvs=4 automatic_artifacts={artifacts}");
}
