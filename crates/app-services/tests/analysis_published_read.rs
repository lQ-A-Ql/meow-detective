#[path = "support/analysis_baseline_case.rs"]
mod baseline_case;
#[path = "support/confirmed_analysis.rs"]
mod confirmed_analysis;
use analysis_core::analysis_service;
use persistence_source::{
    control, runtime,
    store::{
        test_fixtures::{clone_verified_generation_with_control, DatabaseConfig},
        ArtifactRecordStore, PersistMode, ScanDirection,
    },
};
use std::sync::{atomic::AtomicBool, Arc};

#[test]
fn historical_summary_pages_remain_on_the_confirmed_generation_after_new_publication() {
    let workspace = baseline_case::workspace();
    let mut case = baseline_case::AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let result = confirmed_analysis::artifacts(
        &mut case.connection,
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
    let source = persistence_source::SourceWriteSession::open_registered(
        &case.connection,
        &case.root,
        &case.source_id,
    )
    .unwrap();
    let current = runtime::require_source_store_for_write(&source).unwrap();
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

#[test]
fn historical_records_remain_readable_without_using_a_replaced_sources_catalog() {
    let workspace = baseline_case::workspace();
    let mut case = baseline_case::AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    confirmed_analysis::artifacts(
        &mut case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &Arc::new(AtomicBool::new(false)),
    );
    let receipt = analysis_service::current_artifacts_receipt(
        &case.connection,
        &case.case_id,
        &case.source_id,
    )
    .unwrap();
    let summary = || {
        analysis_service::get_source_evidence_summary(
            &case.connection,
            &case.root,
            &case.case_id,
            &case.source_id,
            &receipt,
        )
    };
    summary().unwrap();
    let revisions = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        &case.connection,
    );
    let (_, mut replacement) = revisions
        .current(&case.case_id.0, &case.source_id.0)
        .unwrap();
    replacement.acquisition_id = domain::structure::AcquisitionId(uuid::Uuid::new_v4().to_string());
    revisions
        .bind(&case.case_id.0, &case.source_id.0, &replacement, true)
        .unwrap();
    assert!(matches!(
        summary(),
        Err(analysis_service::AnalysisServiceError::ResultRetired)
    ));
    analysis_service::get_source_linux_system_config_page(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &receipt,
        "systemdServiceUnit",
        0,
        10,
    )
    .unwrap();
}

#[test]
fn historical_metadata_summary_rejects_a_different_current_catalog() {
    let workspace = baseline_case::workspace();
    let mut case = baseline_case::AnalysisCase::new(
        &workspace.path().join("case"),
        &workspace.path().join("evidence"),
        &uuid::Uuid::new_v4().to_string(),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let result = confirmed_analysis::artifacts(
        &mut case.connection,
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
    let source = persistence_source::SourceWriteSession::open_registered(
        &case.connection,
        &case.root,
        &case.source_id,
    )
    .unwrap();
    let original = runtime::require_source_store_for_write(&source).unwrap();
    let name = format!("source.fjall.build.catalog-{}", uuid::Uuid::new_v4());
    let successor =
        persistence_source::store::test_fixtures::clone_catalog_generation_with_control(
            &original,
            &case.source_id.0,
            original.database().path().with_file_name(&name),
            DatabaseConfig::default(),
            &cancel,
            |_| {},
        )
        .unwrap();
    let catalog =
        persistence_source::store::CatalogRecordStore::from_source_store(successor.clone());
    let snapshot = catalog.read_snapshot();
    let mut record = catalog
        .list_all(
            &snapshot,
            &case.source_id.0,
            None,
            ScanDirection::Forward,
            1,
        )
        .unwrap()
        .records
        .remove(0);
    let file = workspace.path().join("evidence/new-input.txt");
    std::fs::write(&file, b"new catalog input\n").unwrap();
    record.id = uuid::Uuid::new_v4().to_string();
    record.parent_id = None;
    record.path = "new-input.txt".into();
    record.name = "new-input.txt".into();
    record.size = Some(file.metadata().unwrap().len());
    record.entry_type = persistence_source::store::CatalogEntryType::File;
    catalog.upsert(&record, PersistMode::SyncAll).unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            case.source_id.0.clone(),
        )],
    )
    .unwrap();
    let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", case.source_id.0),
        &case.source_id.0,
        1,
        case.source_id.0.as_bytes().to_vec(),
    );
    let write = successor
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &successor,
        &case.source_id.0,
        &name,
        &hex::encode(write.batch_digest),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    persistence_source::store::pin_verified_immutable_catalog(
        &successor,
        &case.source_id.0,
        &cancel,
    )
    .unwrap();
    control::generation::bind_generation_if_current(&source, &result.manifest.generation, &name)
        .unwrap();
    drop(snapshot);
    drop(catalog);
    drop(successor);
    let error = analysis_service::get_source_evidence_summary(
        &case.connection,
        &case.root,
        &case.case_id,
        &case.source_id,
        &receipt,
    )
    .unwrap_err();
    assert!(
        matches!(error, analysis_service::AnalysisServiceError::ResultRetired),
        "{error:?}"
    );
}
