use super::*;
use crate::query_sources::QuerySources;
use domain::{graph_query::ListGraphNodesRequest, CaseId, GraphNode, NodeType};

#[test]
fn many_sources_keep_four_sessions_and_resume_equal_timestamp_pages() {
    let root = tempfile::tempdir().unwrap();
    let db = in_memory_case_db();
    let case = CaseId("case-1".into());
    let mut expected = Vec::new();
    let time = "2026-07-01T00:00:00Z";
    for number in 1..=65 {
        let id = if number == 1 {
            "ds-1".to_owned()
        } else {
            format!("source-{number:03}")
        };
        let source = if number == 1 {
            open_fixture_source(root.path(), &DataSourceId(id.clone()))
        } else {
            register_ready_source(&db, root.path(), &id)
        };
        persist_fixture_artifacts(&source, &[make_artifact_at("entry", time)], &case.0, &id)
            .unwrap();
        persistence_source::repositories::GraphRepo::new(&source)
            .insert_nodes_batch(&[GraphNode {
                id: "entry".into(),
                case_id: case.0.clone(),
                node_type: NodeType::File,
                label: id.clone(),
                summary: String::new(),
                tags: vec![],
                created_at: time.into(),
            }])
            .unwrap();
        drop(source);
        expected.push(format!("ds:{id}:entry"));
        if !matches!(number, 1 | 16 | 65) {
            continue;
        }
        expected.sort();
        let mut sessions = QuerySources::new(&db, root.path(), &case).unwrap();
        assert_eq!(sessions.resident_sessions(), 0);
        for source in sessions.ids() {
            sessions.get(&source.0).unwrap();
            assert!(sessions.resident_sessions() <= 4);
        }
        sessions.require_current().unwrap();
        drop(sessions);
        let page = crate::graph_service::list_graph_nodes_for_case(
            &db,
            root.path(),
            &case.0,
            ListGraphNodesRequest {
                offset: 0,
                limit: 100,
            },
        )
        .unwrap();
        assert_eq!(
            page.into_iter().map(|node| node.id).collect::<Vec<_>>(),
            expected
        );
        let mut rows = Vec::new();
        let mut cursor = None;
        loop {
            let page = get_artifact_rows_page_with_cursor_for_case(
                &db,
                root.path(),
                &case,
                None,
                0,
                32,
                cursor.as_deref(),
            )
            .unwrap();
            assert_eq!(page.total, number as u64);
            rows.extend(page.items.into_iter().map(|row| row.id));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(rows, expected);
    }
    let mut sessions = QuerySources::new(&db, root.path(), &case).unwrap();
    sessions.get("ds-1").unwrap();
    domain::structure::revoke_source_generation(&case.0, "ds-1");
    assert!(sessions.get("ds-1").is_err());
    assert!(sessions.require_current().is_err());
}
