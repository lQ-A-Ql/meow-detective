use super::*;

#[test]
fn timeline_graph_preserves_the_persisted_parser_identity() {
    let event = TimelineRecord {
        parent_kind: persistence_source::store::TimelineParentKind::File,
        id: "event".into(),
        data_source_id: "source".into(),
        source_object_id: "file".into(),
        event_type: "FILE_MODIFIED".into(),
        timestamp: chrono::Utc::now(),
        title: "Modified".into(),
        description: String::new(),
        parser_id: Some("filesystem.modified".into()),
        parser_version: Some("1".into()),
        confidence: None,
        source_attribution: None,
        attrs: Default::default(),
    };
    let (_, edges) = graph_records(vec![event], "case", "2026-12-05T00:00:00Z").unwrap();
    let provenance = GraphProvenance::decode(edges[0].provenance.as_deref().unwrap()).unwrap();
    assert_eq!(provenance.schema_version, Some(1));
    assert_eq!(provenance.kind, Some(GraphProvenanceKind::Timeline));
    assert_eq!(
        provenance.source_parser.as_deref(),
        Some("filesystem.modified")
    );
    assert_eq!(provenance.parser_version.as_deref(), Some("1"));
    assert!(provenance.source_rule_id.is_none());
    assert!(provenance.extraction_timestamp.is_none());
}
