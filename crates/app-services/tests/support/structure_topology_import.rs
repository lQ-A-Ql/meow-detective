use std::sync::{atomic::AtomicBool, Arc};

use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{RunOwner, RunState, SourceCaptureRef, StructureSubmission},
    DataSourceId, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::processing::ImportAnalysisMode;
use persistence_source::analysis_results::{read_analysis_result, AnalysisResult};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxImportSetMemberRecord;
use persistence_sqlite::repositories::LinuxImportSetRecord;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use source_reconstruction::cluster_service::SourceTopologyFacts;
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::NATIVE_TOPOLOGY_ADAPTER;

use crate::fixture::Fixture;

const FILES: [(&str, &[u8]); 4] = [
    ("etc/os-release", b"ID=debian\n"),
    (
        "etc/pve/qemu-server/100.conf",
        b"name: testvm\nmemory: 1024\ncores: 1\n",
    ),
    (
        "etc/kubernetes/manifests/kube-apiserver.yaml",
        br#"apiVersion: v1
kind: Pod
metadata:
  name: kube-apiserver
  namespace: kube-system
spec:
  containers:
    - name: kube-apiserver
      image: registry.k8s.io/kube-apiserver:v1.28.0
"#,
    ),
    ("original.bin", b"\0\xfforiginal directory evidence\n"),
];

pub struct Imported {
    pub owner: RunOwner,
    pub state: RunState,
    pub submission: StructureSubmission,
}

pub fn directory_sources(fixture: &mut Fixture, names: &[&str]) -> Imported {
    let configs = names
        .iter()
        .map(|name| {
            let directory = fixture.root.path().join("evidence").join(name);
            for (path, bytes) in FILES {
                let path = directory.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            }
            prepare_import_source_config_with_kind(
                directory.to_str().unwrap(),
                DataSourcePlatform::Linux,
                None,
                Some(DataSourceKind::LogicalDirectory),
            )
            .unwrap()
        })
        .collect();
    let jobs = JobRepo::new(&fixture.connection);
    let job = jobs
        .create(&fixture.case_id.0, "Import topology evidence")
        .unwrap();
    jobs.start(&job).unwrap();
    let created = submit_structure_import(StructureImportRequest {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: configs,
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let owner = created.run.registration.owner;
    let state = execute(fixture, &owner);
    publish_import_outcome(&mut fixture.connection, fixture.root.path(), &owner, state).unwrap();
    Imported {
        owner,
        state,
        submission: serde_json::from_value(created.run.registration.request.payload).unwrap(),
    }
}

pub fn execute(fixture: &mut Fixture, owner: &RunOwner) -> RunState {
    static TRACE: std::sync::Once = std::sync::Once::new();
    TRACE.call_once(|| {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_test_writer()
            .with_env_filter("off,structure_runtime=error,source_kernel::resource_budget=debug")
            .try_init()
            .expect("topology runtime tracing");
    });
    execute_structure_run(StructureRunExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap_or_else(|error| {
        let (in_use, peak) = source_kernel::resources::global_pool().snapshot();
        let host = source_kernel::resources::host_memory_snapshot();
        let run = StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .map(|record| record.map(|record| record.state));
        panic!(
            "topology run failed: {error:?}; state={run:?}, host={host:?}, \
             global_in_use={in_use:?}, global_peak={peak:?}"
        );
    })
}

pub fn start_job(fixture: &Fixture) -> JobId {
    let jobs = JobRepo::new(&fixture.connection);
    let job = jobs
        .create(&fixture.case_id.0, "Observe published topology")
        .unwrap();
    assert!(jobs.start(&job).unwrap());
    job
}

pub fn register_shared_set(fixture: &Fixture, captures: &[SourceCaptureRef]) -> String {
    let id = format!("topology-shared:{}", fixture.case_id.0);
    let repository = LinuxImportSetRepo::new(&fixture.connection);
    let count = captures.len() as u32;
    repository
        .insert(&LinuxImportSetRecord {
            id: id.clone(),
            case_id: fixture.case_id.0.clone(),
            name: "Shared topology evidence".into(),
            root_path: fixture.root.path().join("evidence").display().to_string(),
            import_state: "ready".into(),
            member_count: count,
            ready_count: count,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    let sources = DataSourceRepo::new(&fixture.connection);
    for (index, capture) in captures.iter().enumerate() {
        let source = DataSourceId(capture.source.source_id.clone());
        repository
            .insert_member(&LinuxImportSetMemberRecord {
                import_set_id: id.clone(),
                member_index: index as u32,
                source_path: sources.source_path(&source).unwrap(),
                source_kind: sources.source_kind(&source).unwrap().to_string(),
                data_source_id: Some(source.0),
                import_state: "ready".into(),
                last_error: None,
            })
            .unwrap();
    }
    id
}

pub fn topology_activities(fixture: &Fixture, owner: &RunOwner) -> Vec<RunActivity> {
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 128,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    page.entries
        .into_iter()
        .filter(|row| {
            row.registration
                .definition
                .pointer("/work/adapterId")
                .and_then(serde_json::Value::as_str)
                == Some(NATIVE_TOPOLOGY_ADAPTER)
        })
        .collect()
}

pub fn topology_outputs(
    fixture: &Fixture,
    owner: &RunOwner,
) -> Vec<(RunActivity, AnalysisResult, SourceTopologyFacts)> {
    topology_activities(fixture, owner)
        .into_iter()
        .map(|activity| {
            let definition: ActivityDefinition =
                serde_json::from_value(activity.registration.definition.clone()).unwrap();
            let capture = definition.subject.source().unwrap();
            let receipt = activity
                .registration
                .activity
                .output_receipt
                .as_ref()
                .unwrap();
            let output =
                read_analysis_result(fixture.root.path(), &capture.source, receipt).unwrap();
            let facts = serde_json::from_value(output.output.clone()).unwrap();
            (activity, output, facts)
        })
        .collect()
}

pub fn assert_catalog_bytes(fixture: &Fixture, capture: &SourceCaptureRef) {
    let result = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        capture,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result.counts.files, FILES.len() as u64);
    let mut namespace = result.namespace.unwrap().open(fixture.root.path()).unwrap();
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = namespace.page(cursor.as_deref()).unwrap();
        entries.extend(page.entries.into_iter().filter(|entry| entry.is_file()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            assert!(page.eof_witness.is_some());
            break;
        }
    }
    assert_eq!(entries.len(), FILES.len());
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    let mut reader =
        evidence_access::file_service::SourceReadSession::open_bound(fixture.root.path(), scope)
            .unwrap();
    for (path, expected) in FILES {
        let entry = entries
            .iter()
            .find(|entry| entry.path.ends_with(path))
            .unwrap();
        let actual = reader
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&entry.id, 0, expected.len() as u32 + 1)
            })
            .unwrap();
        assert_eq!(actual, expected, "{path}");
        assert!(reader
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&entry.id, expected.len() as u64, 1)
            })
            .unwrap()
            .is_empty());
    }
}
