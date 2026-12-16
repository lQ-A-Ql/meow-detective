#[path = "support/evidence_case.rs"]
mod fixture;

use std::sync::atomic::AtomicBool;

use app_services::infrastructure_graph_service;
use domain::DataSourceKind;
use persistence_sqlite::repositories::EnvironmentObjectRecord;
use persistence_sqlite::repositories::EnvironmentObjectRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

fn add_source(
    case: &fixture::EvidenceCase,
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    source_id: &str,
) -> persistence_sqlite::DbResult<()> {
    let source_root = case.temp.path().join(source_id);
    let path = "root/etc/cni/net.d/network.conf";
    let bytes = serde_json::to_vec(&serde_json::json!({
        "cniVersion": "1.0.0", "name": source_id, "type": "bridge",
    }))
    .unwrap();
    let actual = source_root.join(path);
    std::fs::create_dir_all(actual.parent().unwrap()).unwrap();
    std::fs::write(&actual, &bytes).unwrap();
    let source = case.building_source(
        connection,
        source_id,
        &source_root,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, source_id, "42", path, bytes.len() as u64);
    let (reference, _) =
        SourceRevisionRepo::new(connection).current(&case.active.meta.id.0, source_id)?;
    EnvironmentObjectRepo::new(connection).insert_if_absent(&EnvironmentObjectRecord {
        id: format!("host:{source_id}"),
        case_id: case.active.meta.id.0.clone(),
        object_kind: "os_instance".into(),
        name: source_id.into(),
        identity_state: "candidate".into(),
        status: "ready".into(),
        provenance_json: serde_json::json!({
            "dataSourceId": source_id, "sourceRevision": reference,
        })
        .to_string(),
    })
}

#[test]
fn network_facts_keep_full_references_when_two_real_sources_share_a_local_file_id() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            for source_id in ["source-a", "source-b"] {
                add_source(&case, connection, source_id)?;
            }
            infrastructure_graph_service::rebuild_infrastructure_graph_for_case(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                &AtomicBool::new(false),
            )
            .unwrap();
            let graph = infrastructure_graph_service::get_infrastructure_graph(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
            )
            .unwrap();
            let mut references = Vec::new();
            for source_id in ["source-a", "source-b"] {
                let fact = graph
                    .network_facts
                    .iter()
                    .find(|fact| {
                        fact.data_source_id == source_id
                            && fact.fact_kind == "cni_network"
                            && fact.subject == "name"
                    })
                    .unwrap();
                assert_eq!(fact.value, source_id);
                assert_eq!(fact.evidence_ref.local_id(), Some("42"));
                assert_eq!(fact.evidence_ref.case_id(), case.active.meta.id.0);
                assert_eq!(fact.evidence_ref.source().unwrap().source_id, source_id);
                let scope = source_kernel::source_runtime::acquire_published_scope(
                    &case.active.case_root,
                    &SourceRevisionRepo::new(connection)
                        .current(&case.active.meta.id.0, source_id)?
                        .0,
                )
                .unwrap();
                assert_eq!(
                    fact.evidence_ref.generation(),
                    Some(&scope.generation_ref().unwrap())
                );
                references.push(fact.evidence_ref.clone());
                assert!(graph
                    .nodes
                    .iter()
                    .any(|node| node.evidence.iter().any(|evidence| {
                        evidence.evidence_ref.as_ref() == Some(&fact.evidence_ref)
                    })));
            }
            assert_ne!(references[0], references[1]);
            Ok(())
        })
        .unwrap();
}

fn refresh_graph(
    case: &fixture::EvidenceCase,
    connection: &mut persistence_sqlite::CaseWriteSession,
) -> domain::infrastructure_graph::InfrastructureGraph {
    infrastructure_graph_service::rebuild_infrastructure_graph_for_case(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        &AtomicBool::new(false),
    )
    .unwrap();
    infrastructure_graph_service::get_infrastructure_graph(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
    )
    .unwrap()
}

fn index(
    case: &fixture::EvidenceCase,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
) {
    let source = domain::DataSourceId("source".into());
    let reference = SourceRevisionRepo::new(connection)
        .current(&case.active.meta.id.0, "source")
        .unwrap()
        .0;
    let scope =
        source_kernel::source_runtime::acquire_published_scope(&case.active.case_root, &reference)
            .unwrap();
    app_services::search_service::clear_source_file_search_cache(&case.active.case_root, "source")
        .unwrap();
    import_core::import_analysis::run_search_index_phase(
        import_core::import_analysis::SearchIndexPhaseOptions {
            scope,
            publication_lease: None,
            case_root: case.active.case_root.clone(),
            db_path: persistence_source::control::registered_source_db_path(
                connection,
                &case.active.case_root,
                &source,
            )
            .unwrap(),
            data_source_id: source.clone(),
            platform: domain::DataSourcePlatform::Windows,
            index_dir: persistence_source::control::registered_source_index_dir(
                connection,
                &case.active.case_root,
                &source,
            )
            .unwrap(),
            cancel_token: std::sync::Arc::new(AtomicBool::new(false)),
        },
    )
    .unwrap();
}

fn search(
    case: &fixture::EvidenceCase,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
) -> domain::file_search::SearchFileResultPage {
    app_services::search_service::search_files_for_case(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        &domain::file_search::SearchFilesRequest {
            query: String::new(),
            match_path: false,
            entry_type: Default::default(),
            extensions: Vec::new(),
            data_source_ids: vec!["source".into()],
            sort_key: Default::default(),
            sort_direction: Default::default(),
            offset: 0,
            limit: 10,
            cursor: None,
        },
    )
    .unwrap()
}

fn replace_catalog(case: &fixture::EvidenceCase) {
    use persistence_source::store::CatalogRecordStore;
    use persistence_source::store::PersistMode;
    use persistence_source::store::SourceStore;
    use persistence_source::test_fixtures::KeyPart;
    use persistence_source::test_fixtures::KeyspaceName;
    use persistence_source::test_fixtures::VersionedEnvelope;
    let source = domain::DataSourceId("source".into());
    let control =
        persistence_source::SourceWriteSession::open_or_create(&case.active.case_root, &source)
            .unwrap();
    let mut entry = persistence_source::repositories::FileRepo::new(&control)
        .find_by_id(&domain::FileEntryId("42".into()))
        .unwrap()
        .unwrap();
    entry.name = "revised-network.conf".into();
    let name = "source.fjall.build.catalog-replacement";
    let store = SourceStore::open(
        case.active.case_root.join("sources/source").join(name),
        Default::default(),
    )
    .unwrap();
    CatalogRecordStore::from_source_store(store.clone())
        .upsert(
            &persistence_source::repositories::file_record(&entry),
            PersistMode::SyncAll,
        )
        .unwrap();
    let receipt = store
        .write_envelope(
            KeyspaceName::Meta,
            persistence_source::test_fixtures::encode_key(
                "projection",
                &[KeyPart::Text("source".into())],
            )
            .unwrap(),
            &VersionedEnvelope::new(
                "source_projection_complete",
                1,
                "projection:source",
                "source",
                1,
                b"source".to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &store,
        "source",
        "catalog-replacement",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    persistence_source::control::bind_generation(&control, name).unwrap();
}

#[test]
fn equal_size_catalog_replacement_rejects_old_search_and_graph_references_before_viewer_reads() {
    let case = fixture::EvidenceCase::new();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<()> {
            add_source(&case, connection, "source")?;
            index(&case, connection);
            let original_search = search(&case, connection);
            let original_graph = refresh_graph(&case, connection);
            let search_ref = original_search.items[0].evidence_ref.clone();
            let graph_ref = original_graph.network_facts[0].evidence_ref.clone();
            assert_eq!(search_ref, graph_ref);
            replace_catalog(&case);
            let current = persistence_source::runtime::open_source_read_only(
                &case.active.case_root,
                "source",
            )
            .unwrap();
            assert_eq!(
                current
                    .catalog_count(&current.snapshot(), "source")
                    .unwrap(),
                1
            );
            let service = app_services::evidence::EvidenceService::new(
                std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default()),
                std::sync::Arc::new(
                    evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default(),
                ),
            );
            for reference in [&search_ref, &graph_ref] {
                assert!(service
                    .open(
                        connection,
                        &case.active.case_root,
                        &case.active.meta.id,
                        reference,
                        None
                    )
                    .is_err());
            }
            assert!(search(&case, connection).items.is_empty());
            let current_graph = refresh_graph(&case, connection);
            assert_ne!(
                current_graph.network_facts[0].evidence_ref.generation(),
                graph_ref.generation()
            );
            index(&case, connection);
            let current_search = search(&case, connection);
            assert_eq!(current_search.items.len(), 1);
            assert_eq!(
                current_search.items[0].evidence_ref,
                current_graph.network_facts[0].evidence_ref
            );
            let opened = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &current_search.items[0].evidence_ref,
                    None,
                )
                .unwrap();
            let actual = service
                .read(
                    &case.active.meta.id,
                    &domain::evidence_io::FileRangeRequest {
                        handle_id: opened.info.handle_id.clone(),
                        offset: 0,
                        length: opened.info.size as u32,
                    },
                )
                .unwrap();
            assert_eq!(
                actual.range.raw_bytes,
                std::fs::read(
                    case.temp
                        .path()
                        .join("source/root/etc/cni/net.d/network.conf")
                )
                .unwrap()
            );
            service
                .close(&case.active.meta.id, &opened.info.handle_id)
                .unwrap();
            Ok(())
        })
        .unwrap();
}
