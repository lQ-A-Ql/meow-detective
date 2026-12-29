use super::*;
use app_services::evidence::EvidenceService;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_core::FileSystemReader;

#[test]
fn graph_oracle_normalizes_ids_but_preserves_uuid_evidence() {
    fn graph(id: &str, label: &str, provenance: &str) -> [streaming::Fingerprint; 2] {
        use domain::{EdgeType, GraphEdge, GraphNode, NodeType};
        use persistence_source::repositories::GraphRepo;

        let root = workspace();
        let conn = SourceWriteSession::open_or_create(root.path(), &DataSourceId("source".into()))
            .unwrap();
        let repo = GraphRepo::new(&conn);
        let node = |id: &str, label: &str| GraphNode {
            id: id.into(),
            case_id: "case".into(),
            node_type: NodeType::File,
            label: label.into(),
            summary: String::new(),
            tags: vec![],
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        repo.insert_nodes_batch(&[node(id, label), node("fixed", "fixed")])
            .unwrap();
        repo.insert_edges_batch(&[GraphEdge {
            id: "edge".into(),
            case_id: "case".into(),
            source_id: id.into(),
            target_id: "fixed".into(),
            edge_type: EdgeType::Contains,
            confidence: None,
            provenance: Some(serde_json::json!({"literal": provenance}).to_string()),
            created_at: "2026-01-01T00:00:00Z".into(),
        }])
        .unwrap();
        let identities =
            streaming::configure_graph_identity_map(&conn, vec![(id.into(), "__node__".into())]);
        [queries::NODES, queries::EDGES]
            .map(|query| streaming::fingerprint_graph(&conn, &[query], &identities))
    }

    let a = "00000000-0000-4000-8000-000000000001";
    let b = "ffffffff-ffff-4fff-8fff-ffffffffffff";
    let baseline = graph(a, a, a);
    assert_eq!(baseline, graph(b, a, a));
    let changed_label = graph(b, b, a);
    assert_ne!(baseline[0], changed_label[0]);
    assert_eq!(baseline[1], changed_label[1]);
    let changed_provenance = graph(b, a, b);
    assert_eq!(baseline[0], changed_provenance[0]);
    assert_ne!(baseline[1], changed_provenance[1]);
}

#[test]
fn search_oracle_canonicalizes_generated_id_ties_without_changing_membership() {
    fn capture(reverse: bool) -> serde_json::Value {
        let temp = tempfile::tempdir().unwrap();
        let index = search::SearchIndex::create(temp.path()).unwrap();
        let mut writer = index.metadata_writer().unwrap();
        let low = "00000000-0000-4000-8000-000000000001";
        let high = "ffffffff-ffff-4fff-8fff-ffffffffffff";
        let raw = if reverse { [high, low] } else { [low, high] };
        let documents: Vec<_> = raw
            .iter()
            .zip(["Same.txt", "same.txt"])
            .map(|(id, path)| search::SearchFileDocument {
                file_id: (*id).into(),
                path: path.into(),
                name: path.into(),
                extension: "txt".into(),
                entry_type: "file".into(),
                size: Some(1),
                modified_at: None,
                deleted: false,
                hidden: false,
                system: false,
                encrypted: false,
            })
            .collect();
        writer.add_documents(&documents).unwrap();
        writer.commit().unwrap();
        let normalizer = streaming::identity_map(vec![
            (raw[0].into(), "__file_A__".into()),
            (raw[1].into(), "__file_B__".into()),
        ]);
        semantics::search_ids(&index, "same", &normalizer)
    }
    let forward = capture(false);
    let reversed = capture(true);
    assert_eq!(forward["documents"], 2);
    assert_eq!(forward, reversed);
}

#[test]
fn catalog_sidecar_localizes_each_business_field_mutation() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fixture.raw");
    std::fs::write(&path, fixture::image(32)).unwrap();
    with_import(&path, true, 1, |source, case, id, _| {
        let replacements = canonical_identity_replacements(source, case, id);
        let original = native_catalog_snapshot(source, &replacements);
        let normalizer = streaming::configure_graph_identity_map(source, replacements);
        let before = semantics::catalog_from_rows(&original);
        let target = original
            .iter()
            .find(|row| matches!(&row[3], Value::Text(name) if name == "file-16.txt"))
            .map(|row| match &row[0] {
                Value::Text(id) => id.clone(),
                _ => panic!("catalog id is not text"),
            })
            .unwrap();
        for (column, index, value) in [
            ("path", 2, Value::Text("changed/path".into())),
            ("parent_id", 1, Value::Text("mft:0:999".into())),
            ("size", 5, Value::Integer(987)),
            (
                "modified_at",
                15,
                Value::Text("2026-10-16T12:00:00Z".into()),
            ),
            ("hidden", 8, Value::Integer(1)),
        ] {
            let mut changed_rows = original.clone();
            let row = changed_rows
                .iter_mut()
                .find(|row| matches!(&row[0], Value::Text(id) if id == &target))
                .unwrap();
            row[index] = value;
            let after = semantics::catalog_from_rows(&changed_rows);
            let changed: Vec<_> = before["columns"]
                .as_object()
                .unwrap()
                .iter()
                .filter_map(|(name, hash)| {
                    (hash != &after["columns"][name]).then_some(name.as_str())
                })
                .collect();
            assert_eq!(changed, [column], "field localization");
            assert_ne!(before["idHashBuckets"], after["idHashBuckets"]);
            assert_eq!(before, semantics::catalog_from_rows(&original));
        }
        drop(normalizer);
    });
}

#[test]
#[ignore = "heavy full-import benchmark; run explicitly with --ignored"]
fn indexed_fragmented_scenario_is_reproducible_and_preserves_catalog_and_bytes() {
    let bytes = scenarios::image(128, "indexed-fragmented");
    assert_eq!(bytes, scenarios::image(128, "indexed-fragmented"));
    let temp = tempfile::tempdir().unwrap();
    let raw = temp.path().join("rich.raw");
    let e01 = temp.path().join("rich.E01");
    std::fs::write(&raw, &bytes).unwrap();
    fixture::write_e01(&e01, &bytes).unwrap();
    let ntfs = fs_ntfs::NtfsReader::open(
        Box::new(evidence_core::RawImageReader::open(&raw).unwrap()),
        0,
    )
    .unwrap();
    let listing = ntfs
        .list_directory_entries_with_sequence_by_inode(5)
        .unwrap();
    assert!(listing.iter().any(|(e, _)| e.name == "indexed-17.txt"));
    let mut logical = Vec::new();
    ntfs.open_file("mft:17")
        .unwrap()
        .read_to_end(&mut logical)
        .unwrap();
    assert_eq!(
        logical,
        [vec![b'A'; 1024], vec![b'B'; 276], vec![0; 500]].concat()
    );
    assert_eq!(
        ntfs.file_size_by_inode(18).unwrap(),
        Some(fixture::FILE_CONTENT.len() as u64)
    );
    let first = import_with_workers(&raw, true, 1);
    let second = import_with_workers(&e01, true, 4);
    assert_eq!(first.catalog, second.catalog);
    assert_eq!(first.graph, second.graph);
    assert_eq!(first.timeline, second.timeline);
    let a = streaming::capture_import_profile(&raw, 1);
    let b = streaming::capture_import_profile(&e01, 4);
    assert_eq!(a["oracleVersion"], 3);
    assert_eq!(a["semanticOracle"]["version"], 3);
    for field in [
        "oracleVersion",
        "catalogSha256",
        "graphSha256",
        "timelineSha256",
        "semanticOracle",
    ] {
        assert_eq!(a[field], b[field], "Canonical fingerprint parity: {field}");
    }
    assert!(
        a["semanticOracle"]["catalog"]["directories"]
            .as_u64()
            .unwrap()
            >= 2
    );
    assert!(a["semanticOracle"]["catalog"]["deleted"].as_u64().unwrap() > 0);
}

#[test]
fn actual_import_search_preview_extraction_and_projection_retry_are_stable() {
    use app_services::analysis as timeline_service;
    use app_services::analysis::TimelineQuery;
    use persistence_source::repositories::SourceMetaRepo;
    use persistence_source::repositories::TIMELINE_CURSOR_REVISION_KEY;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("full.raw");
    std::fs::write(&path, fixture::image(32)).unwrap();
    let metadata = streaming::capture_import_profile(&path, 1);
    with_import_context(
        &path,
        true,
        4,
        ImportAnalysisMode::FullContent,
        |conn, case_conn, root, case, source, _| {
            let normalizer = streaming::configure_graph_identity_map(
                conn,
                canonical_identity_replacements(conn, case, source),
            );
            let oracle = semantics::capture(conn, case_conn, root, case, source, &normalizer);
            assert_eq!(oracle["catalog"], metadata["semanticOracle"]["catalog"]);
            assert_eq!(
                oracle["previewExtraction"],
                metadata["semanticOracle"]["previewExtraction"]
            );
            assert!(
                oracle["search"][2]["documents"].as_u64().unwrap() > 0,
                "full-content hello query"
            );
            assert_eq!(metadata["semanticOracle"]["search"][2]["documents"], 0);
            let case_id = domain::CaseId(case.into());
            let first = timeline_service::query_timeline_filtered_for_case(
                case_conn,
                root,
                &case_id,
                TimelineQuery::unfiltered(0, 7),
            )
            .unwrap();
            let initial_cursor = first.next_cursor.clone().unwrap();
            let mut ids = std::collections::HashSet::new();
            let mut page = first;
            loop {
                for event in page.items {
                    assert!(event.id.starts_with(&format!("ds:{source}:")));
                    assert!(ids.insert(event.id));
                }
                let Some(cursor) = page.next_cursor else {
                    break;
                };
                page = timeline_service::query_timeline_filtered_for_case(
                    case_conn,
                    root,
                    &case_id,
                    TimelineQuery {
                        cursor: Some(&cursor),
                        ..TimelineQuery::unfiltered(0, 7)
                    },
                )
                .unwrap();
            }
            assert_eq!(
                ids.len() as u64,
                persistence_source::repositories::TimelineRepo::new(conn)
                    .count()
                    .unwrap()
            );
            let mut writable = persistence_source::SourceWriteSession::open_or_create(
                root,
                &DataSourceId(source.into()),
            )
            .unwrap();
            let revision = SourceMetaRepo::new(&writable)
                .read(TIMELINE_CURSOR_REVISION_KEY)
                .unwrap();
            let mut before_rows = native_timeline_snapshot(conn, &normalizer.replacements());
            before_rows.extend(snapshot(conn, queries::NODES, &normalizer.replacements()));
            before_rows.extend(snapshot(conn, queries::EDGES, &normalizer.replacements()));
            let before = streaming::fingerprint_canonical_rows(before_rows);
            let retry = structure_runtime::runs::materialize_file_activity(
                &mut writable,
                DataSourcePlatform::Windows,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(retry.already_projected && retry.graph_complete);
            assert_eq!(
                revision,
                SourceMetaRepo::new(&writable)
                    .read(TIMELINE_CURSOR_REVISION_KEY)
                    .unwrap()
            );
            assert_eq!(before, {
                let mut after_rows = native_timeline_snapshot(conn, &normalizer.replacements());
                after_rows.extend(snapshot(conn, queries::NODES, &normalizer.replacements()));
                after_rows.extend(snapshot(conn, queries::EDGES, &normalizer.replacements()));
                streaming::fingerprint_canonical_rows(after_rows)
            });
            let fjall = persistence_source::runtime::open_source_read_write(root, source).unwrap();
            let invalidation_event = persistence_source::store::TimelineRecord {
                id: "__cursor-invalidation__".into(),
                data_source_id: source.into(),
                source_object_id: "__probe__".into(),
                parent_kind: persistence_source::store::TimelineParentKind::File,
                event_type: "Fixture".into(),
                timestamp: chrono::Utc::now(),
                title: "cursor invalidation".into(),
                description: String::new(),
                parser_id: Some("fixture".into()),
                parser_version: Some("1".into()),
                confidence: Some(1.0),
                source_attribution: None,
                attrs: Default::default(),
            };
            fjall
                .timeline_upsert(
                    &invalidation_event,
                    persistence_source::store::PersistMode::SyncAll,
                )
                .unwrap();
            fjall
                .timeline_delete(
                    source,
                    &invalidation_event.id,
                    persistence_source::store::PersistMode::SyncAll,
                )
                .unwrap();
            drop(fjall);
            assert!(timeline_service::query_timeline_filtered_for_case(
                case_conn,
                root,
                &case_id,
                TimelineQuery {
                    cursor: Some(&initial_cursor),
                    ..TimelineQuery::unfiltered(0, 7)
                }
            )
            .is_err());
            let id: String = native_catalog_snapshot(conn, &normalizer.replacements())
                .iter()
                .find(|row| matches!(&row[3], Value::Text(name) if name == "file-16.txt"))
                .and_then(|row| match &row[0] {
                    Value::Text(id) => Some(id.clone()),
                    _ => None,
                })
                .unwrap();
            let global = format!("ds:{source}:{id}");
            let file_ref =
                file_service::get_file_metadata_for_case(case_conn, root, &case_id, &global)
                    .unwrap()
                    .evidence_ref;
            let preview = Arc::new(file_service::PreviewRuntimeRegistry::default());
            let evidence = EvidenceService::new(
                preview.clone(),
                Arc::new(BitLockerUnlockRegistry::default()),
            );
            let opened = evidence
                .open(case_conn, root, &case_id, &file_ref, None)
                .unwrap();
            let range = evidence
                .read(
                    &case_id,
                    &domain::evidence_io::FileRangeRequest {
                        handle_id: opened.info.handle_id.clone(),
                        offset: 2,
                        length: 5,
                    },
                )
                .unwrap();
            assert_eq!(range.range.raw_bytes, fixture::FILE_CONTENT[2..7]);
            assert!(evidence.close(&case_id, &opened.info.handle_id).unwrap());
            let missing_source = domain::structure::SourceRevisionRef {
                source_id: "absent".into(),
                ..file_ref.source().unwrap().clone()
            };
            let missing_reference = domain::evidence_lineage::EvidenceRef::file(
                domain::evidence_lineage::GenerationRef::new(
                    missing_source,
                    file_ref.generation().unwrap().generation(),
                )
                .unwrap(),
                FileEntryId(id),
            )
            .unwrap();
            assert!(evidence
                .open(case_conn, root, &case_id, &missing_reference, None)
                .is_err());
            assert_eq!(preview.stats().unwrap().session_count, 0);
        },
    );
}
