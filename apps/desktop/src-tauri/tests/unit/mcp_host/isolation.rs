use super::*;
use crate::tests::unified_import;
use domain::{DataSourceKind, DataSourcePlatform};
use persistence_sqlite::repositories::{DataSourceRepo, JobRepo};
use std::sync::{atomic::AtomicBool, Arc};

#[tokio::test]
async fn listener_conflict_leaves_the_bound_case_available_for_import() {
    let workspace = tempfile::tempdir().unwrap();
    let state = AppState::new(workspace.path().to_owned());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let result = state.mcp_host().start_on(state.clone(), address).await;
    assert!(matches!(result, Err(McpHostError::Bind(_))));
    assert!(state.mcp_host().status().unwrap().listener.is_none());

    let active =
        app_services::cases::create_case(workspace.path(), "Import isolation", None).unwrap();
    let path = workspace.path().join("volume.raw");
    let bytes = testing::builders::minimal_ext4_image();
    std::fs::write(&path, &bytes).unwrap();
    state.set_test_case(Some(active));
    let bound = crate::state::require_active_case(&state).unwrap();
    state
        .with_case_write_session(&bound, |db| {
            let config = import_core::pipeline::prepare_import_source_config_with_kind(
                path.to_str().unwrap(),
                DataSourcePlatform::Linux,
                None,
                Some(DataSourceKind::Raw),
            )
            .unwrap();
            let job = JobRepo::new(db)
                .create(&bound.case_id, "Import while MCP is unavailable")
                .unwrap();
            unified_import::execute(
                db,
                &bound.meta.id,
                &bound.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &Arc::new(AtomicBool::new(false)),
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
                    capabilities: state.structure_run_capabilities().as_ref(),
                },
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    state
        .with_case_read_session(&bound, |db| {
            let repo = DataSourceRepo::new(db);
            let sources = repo.find_by_case(&bound.meta.id).unwrap();
            assert_eq!(sources.len(), 1);
            assert_eq!(
                repo.find_storage(&sources[0].id)
                    .unwrap()
                    .unwrap()
                    .import_state,
                "ready"
            );
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    assert!(state.mcp_host().status().unwrap().listener.is_none());
    persistence_source::runtime::close_case_source_stores(&bound.case_root).unwrap();
}
