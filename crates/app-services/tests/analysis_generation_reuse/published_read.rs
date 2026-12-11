use super::{baseline_case, confirmed_analysis};
use analysis_core::analysis_service;
use persistence_source::{
    control,
    fjall::{
        clone_verified_generation_with_control, ArtifactRecordStore, DatabaseConfig, PersistMode,
        ScanDirection,
    },
    runtime,
};
use std::sync::{atomic::AtomicBool, Arc};

#[test]
fn historical_summary_pages_remain_on_the_confirmed_generation_after_new_publication() {
    let workspace = baseline_case::workspace();
    let case = baseline_case::AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let result = confirmed_analysis::artifacts(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &cancel,
    );
    let receipt = analysis_service::current_artifacts_receipt(
        &case.connection,
        &case.case_id,
        &case.source_id,
    )
    .unwrap();
    let page = |offset| {
        analysis_service::get_source_linux_summary(
            &case.connection,
            &case.root,
            &case.case_id,
            &case.source_id,
            &receipt,
            offset,
            1,
        )
        .unwrap()
    };
    let first = page(0);
    assert_eq!(first.bash_command_count, 2);
    assert_eq!(first.bash_commands.len(), 1);
    assert_eq!(first.result.as_ref(), Some(&receipt));
    let identity = first.bash_commands[0].identity.as_ref().unwrap();
    assert_eq!(
        identity.origin.storage_generation,
        result.manifest.generation
    );
    assert_eq!(
        identity.origin.publication,
        domain::query_page::ResultPublication::Confirmed
    );
    assert_eq!(
        identity.evidence_ref.local_id(),
        Some(first.bash_commands[0].artifact_id.as_str())
    );
    let source =
        control::open_registered_source_db(&case.connection, &case.root, &case.source_id).unwrap();
    let current = runtime::require_source_store(&source).unwrap();
    let attempt = format!("analysis-{}", uuid::Uuid::new_v4());
    let name = format!("source.fjall.build.{attempt}");
    let path = current.database().path().with_file_name(&name);
    let (next, verified) = clone_verified_generation_with_control(
        &current,
        &current.database().read_snapshot(),
        &case.source_id.0,
        &path,
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(next.clone());
    let records = artifacts
        .list_by_type(
            &artifacts.read_snapshot(),
            &case.source_id.0,
            "LinuxBashCommand",
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records;
    assert_eq!(records.len(), 2);
    artifacts
        .delete(&case.source_id.0, &records[0].id, PersistMode::SyncAll)
        .unwrap();
    verified.seal(&next, &attempt, &cancel).unwrap();
    control::generation::bind_generation_if_current(&source, &result.manifest.generation, &name)
        .unwrap();
    drop(artifacts);
    drop(next);
    let latest = analysis_service::get_linux_artifact_summary(&source, 0, 10).unwrap();
    assert_eq!(latest.bash_command_count, 1);
    let second = page(1);
    assert_eq!(second.bash_command_count, 2);
    assert_eq!(second.bash_commands.len(), 1);
    assert_eq!(second.result.as_ref(), Some(&receipt));
    assert_eq!(
        second.bash_commands[0].identity.as_ref().unwrap().origin,
        identity.origin
    );
    assert_ne!(
        first.bash_commands[0].artifact_id,
        second.bash_commands[0].artifact_id
    );
    drop(current);
    let original_path = path.with_file_name(&result.manifest.generation);
    let guard = runtime::close_source_store_at_path(&original_path)
        .unwrap()
        .unwrap();
    std::fs::remove_dir_all(&original_path).unwrap();
    drop(guard);
    let error = analysis_service::get_source_linux_summary(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &receipt,
        0,
        1,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        analysis_service::AnalysisServiceError::ResultRetired
    ));
}
