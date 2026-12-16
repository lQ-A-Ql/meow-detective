use super::*;
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;

#[test]
fn dictionary_registry_preserves_the_original_scope_and_rejects_a_replaced_revision() {
    use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
    use persistence_sqlite::repositories::DataSourceRepo;
    use persistence_sqlite::repositories::SourceRevisionRepo;
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/test-workspaces/bitlocker-dictionary-revision");
    std::fs::create_dir_all(&parent).unwrap();
    let directory = tempfile::tempdir_in(parent).unwrap();
    let active =
        app_services::case_service::create_case(directory.path(), "Dictionary input", None)
            .unwrap();
    let image = directory.path().join("evidence.raw");
    std::fs::write(&image, vec![0_u8; 8192]).unwrap();
    let content = evidence_access::source_runtime::content::capture(
        &image,
        &DataSourceKind::Raw,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = DataSource {
                id: DataSourceId("source".into()),
                name: "Evidence".into(),
                kind: DataSourceKind::Raw,
                source_path: image.clone(),
                imported_at: chrono::Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            };
            DataSourceRepo::new(connection).insert_with_storage(
                &active.meta.id,
                &source,
                &persistence_source::control::source_storage("source", Some("windows"), None),
            )?;
            let revisions = SourceRevisionRepo::new(connection);
            let original = revisions.bind(
                &active.meta.id.0,
                "source",
                &domain::structure::SourceRevisionContent::observed(
                    AcquisitionId("original".into()),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )?;
            let scope = SourceReadScope::acquire_physical(&active.case_root, &original)
                .unwrap()
                .with_backing_files(std::slice::from_ref(&image))
                .unwrap();
            let registry = BitLockerDictionaryAttackRegistry::default();
            let task = registry
                .admit(
                    binding_for_scope(&scope),
                    2,
                    BitLockerDictionaryBackend::Cpu,
                    1024,
                )
                .unwrap();
            let manager = TaskManager::new();
            let (ready, started) = std::sync::mpsc::channel();
            let (release, waiting) = std::sync::mpsc::channel();
            let task_id = task.task_id.clone();
            manager
                .spawn_scoped(
                    task_id.clone(),
                    TaskScope::data_source(&original.case_id, &original.source_id, &task_id),
                    Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    move || {
                        scope.validate_full().map_err(|error| error.to_string())?;
                        ready.send(()).unwrap();
                        waiting.recv().unwrap();
                        scope.validate_cached().map_err(|error| error.to_string())
                    },
                )
                .unwrap();
            assert!(!registry.registered(&task_id));
            started.recv_timeout(Duration::from_secs(5)).unwrap();
            let replacement = revisions.bind(
                &active.meta.id.0,
                "source",
                &domain::structure::SourceRevisionContent::observed(
                    AcquisitionId("replacement".into()),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                true,
            )?;
            assert_eq!(
                std::fs::metadata(&image).unwrap().len(),
                content.logical_size
            );
            assert!(registry.get(&task_id, &replacement).is_none());
            assert!(!registry.request_cancel(&task_id, &replacement));
            assert!(registry
                .reconcile_volume(&replacement, 2, |task| manager.is_running(task))
                .is_none());
            release.send(()).unwrap();
            assert_eq!(
                manager.wait_task(&task_id, Duration::from_secs(5)).unwrap(),
                Err(source_kernel::source_runtime::SourceInvalidated.to_string())
            );
            assert_eq!(
                registry
                    .reconcile_volume(&original, 2, |task| manager.is_running(task))
                    .unwrap()
                    .phase,
                BitLockerDictionaryPhase::Failed
            );
            let current = SourceReadScope::acquire_physical(&active.case_root, &replacement)
                .unwrap()
                .with_backing_files(std::slice::from_ref(&image))
                .unwrap();
            let next = registry
                .admit(
                    binding_for_scope(&current),
                    2,
                    BitLockerDictionaryBackend::Gpu,
                    2048,
                )
                .unwrap();
            assert_ne!(task_id, next.task_id);
            assert_eq!(next.binding.capture().source, replacement);
            assert!(!registry.progress(&task_id, 1, 16, 1024));
            Ok(())
        })
        .unwrap();
}
