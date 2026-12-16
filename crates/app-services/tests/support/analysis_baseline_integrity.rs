use std::{collections::BTreeSet, sync::Arc};

use domain::structure::RunState;
use persistence_source::store::{
    ArtifactRecordStore, PersistMode, ScanDirection, SourceStore, TimelineRecordStore,
};
use persistence_sqlite::repositories::job_repo::JobRepo;
use structure_runtime::{
    structure_import_service::{
        submit_structure_processing, NativeProcessingSelection, StructureProcessingRequest,
    },
    structure_run_service::StructureRunExecution,
};

use crate::plugin_runtime::PluginCase;

pub fn confirmed_native_case() -> PluginCase {
    let link = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/windows-parsers/notepad-xp.lnk"),
    )
    .unwrap();
    let fixture = PluginCase::with_files(
        &["good"],
        crate::plugin_fixture_util::stage_plugins,
        &[(
            "Users/alice/AppData/Roaming/Microsoft/Windows/Recent/notepad.lnk",
            &link,
        )],
    );
    let mut connection = fixture.active.write_session().unwrap();
    let job = JobRepo::new(&*connection)
        .create(&fixture.active.meta.id.0, "Confirmed native timeline")
        .unwrap();
    let created = submit_structure_processing(StructureProcessingRequest {
        connection: &mut connection,
        case_root: &fixture.active.case_root,
        capture: &fixture.capture,
        job_id: &job,
        request_key: "confirmed-native-timeline",
        selection: NativeProcessingSelection::Artifacts,
        max_analysis_workers: Some(1),
    })
    .unwrap();
    let capabilities =
        app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
            .with_plugins(analysis_plugins::plugin_loader::PluginLoadReport::default());
    let state = structure_runtime::structure_run_control_service::execute_and_publish(
        StructureRunExecution {
            connection: &mut connection,
            case_root: &fixture.active.case_root,
            active_case_id: &fixture.active.meta.id,
            owner: &created.run.registration.owner,
            cancel: &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            capabilities: &capabilities,
        },
        None,
        || {},
    )
    .unwrap();
    assert!(matches!(state, RunState::Succeeded | RunState::Partial));
    drop(connection);
    let (_, confirmed) = fixture.confirmed();
    assert_eq!(confirmed.counts.timeline_records, 3);
    assert!(confirmed.counts.artifact_records > 0);
    fixture
}

fn confirmed_store(fixture: &PluginCase) -> std::sync::Arc<SourceStore> {
    let (_, confirmed) = fixture.confirmed();
    let source_directory = persistence_source::control::paths::source_dir(
        &fixture.active.case_root,
        &fixture.source_id(),
    );
    let runtime = persistence_source::runtime::ReadWriteStorageRuntime::open(
        source_directory.join(confirmed.manifest.generation),
    )
    .unwrap();
    Arc::new(runtime.source().source_store().clone())
}

pub fn modify_artifact(fixture: &PluginCase) {
    let store = confirmed_store(fixture);
    let artifacts = ArtifactRecordStore::from_source_store((*store).clone());
    let mut page = artifacts
        .list_by_source(
            &artifacts.read_snapshot(),
            &fixture.source_id().0,
            None,
            ScanDirection::Forward,
            1,
        )
        .unwrap();
    let mut record = page.records.remove(0);
    record.attrs["modified_after_confirmation"] = serde_json::json!(true);
    artifacts
        .upsert_batch_independent(&[record.clone()], PersistMode::SyncAll)
        .unwrap();
    assert_eq!(
        artifacts
            .get(
                &artifacts.read_snapshot(),
                &fixture.source_id().0,
                &record.id
            )
            .unwrap(),
        Some(record),
    );
}

pub fn modify_timeline(fixture: &PluginCase) {
    let store = confirmed_store(fixture);
    let timeline = TimelineRecordStore::from_source_store((*store).clone());
    let mut page = timeline
        .scan_by_source_bounded(
            &timeline.read_snapshot(),
            &fixture.source_id().0,
            None,
            1,
            4 * 1024 * 1024,
        )
        .unwrap();
    let mut record = page.records.remove(0);
    record.description.push_str(" modified after confirmation");
    timeline
        .upsert_batch_independent(&[record.clone()], PersistMode::SyncAll)
        .unwrap();
    assert_eq!(
        timeline
            .get(
                &timeline.read_snapshot(),
                &fixture.source_id().0,
                &record.id
            )
            .unwrap(),
        Some(record),
    );
}

pub fn generation_names(fixture: &PluginCase) -> BTreeSet<String> {
    std::fs::read_dir(persistence_source::control::paths::source_dir(
        &fixture.active.case_root,
        &fixture.source_id(),
    ))
    .unwrap()
    .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
    .filter(|name| name.starts_with("source.fjall"))
    .collect()
}
