use super::*;
mod cache_revision;
mod coverage_order;
mod lookup;
use crate::tests::query_identity;
crate::native_source_test_support!();
use chrono::Utc;
use domain::analysis_query::CorrelationCoverageStatusDto;
use domain::analysis_query::CorrelationNodeKind;
use domain::artifact_query::ArtifactRow;
use domain::{
    Artifact, ArtifactId, CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    EntryType, FileEntry, FileEntryId, TimelineEvent, TimelineEventId,
};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_source::SourceWriteAccess;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use test_support::NativeSourceFixture;

fn setup_case_db() -> NativeSourceFixture {
    NativeSourceFixture::new("ds-1", "case-1")
}

fn setup_case_db_without_source() -> CaseWriteSession {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();

    CaseRepo::new(&conn)
        .create(&domain::CaseMeta {
            id: CaseId("case-1".to_string()),
            name: "Case".to_string(),
            number: None,
            examiner: None,
            notes: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        })
        .unwrap();
    conn
}

fn insert_file(conn: &(impl SourceWriteAccess + ?Sized), id: &str, path: &str, deleted: bool) {
    FileRepo::new(conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId(id.to_string()),
            parent_id: None,
            data_source_id: DataSourceId("ds-1".to_string()),
            path: path.to_string(),
            name: super::rules::basename(path),
            entry_type: EntryType::File,
            size: Some(1024),
            ext: Some("exe".to_string()),
            deleted,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
}

fn insert_artifact(
    conn: &(impl SourceWriteAccess + ?Sized),
    id: &str,
    family: &str,
    source_object_id: Option<&str>,
    attrs: BTreeMap<String, Value>,
) {
    ArtifactRepo::new(conn)
        .insert_batch(
            &[Artifact {
                id: ArtifactId(id.to_string()),
                family: family.to_string(),
                title: format!("{family} artifact"),
                summary: "fixture".to_string(),
                source_object_id: source_object_id.map(|value| FileEntryId(value.to_string())),
                extractor_id: Some(family.to_ascii_lowercase()),
                extractor_version: Some("1.0.0".to_string()),
                confidence: Some(0.91),
                source_attribution: Some("fixture".to_string()),
                created_at: Utc::now(),
                attrs,
            }],
            "case-1",
            "ds-1",
        )
        .unwrap();
}

fn register_source(case_conn: &(impl CaseWriteAccess + ?Sized), case_id: &CaseId, source_id: &str) {
    let ds_id = DataSourceId(source_id.to_string());
    DataSourceRepo::new(case_conn)
        .insert_with_storage(
            case_id,
            &DataSource {
                id: ds_id.clone(),
                name: source_id.to_string(),
                kind: DataSourceKind::Raw,
                source_path: format!("C:/evidence/{source_id}.raw").into(),
                imported_at: Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            },
            &persistence_source::control::source_storage(&ds_id.0, Some("linux"), None),
        )
        .unwrap();
    DataSourceRepo::new(case_conn)
        .update_import_state(&ds_id, "ready", None)
        .unwrap();
    query_identity::register(case_conn, case_id, &ds_id).unwrap();
}

fn insert_source_correlation_fixture(case_root: &std::path::Path, source_id: &str, title: &str) {
    let ds_id = DataSourceId(source_id.to_string());
    let source_conn = persistence_source::control::open_source_db(case_root, &ds_id).unwrap();
    FileRepo::new(&source_conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId("file-1".to_string()),
            parent_id: None,
            data_source_id: ds_id.clone(),
            path: format!("C:/{title}/cmd.exe"),
            name: "cmd.exe".to_string(),
            entry_type: EntryType::File,
            size: Some(1024),
            ext: Some("exe".to_string()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    ArtifactRepo::new(&source_conn)
        .insert_batch(
            &[Artifact {
                id: ArtifactId("artifact-1".to_string()),
                family: "Prefetch".to_string(),
                title: format!("{title} prefetch"),
                summary: "fixture".to_string(),
                source_object_id: Some(FileEntryId("file-1".to_string())),
                extractor_id: Some("prefetch".to_string()),
                extractor_version: Some("1.0.0".to_string()),
                confidence: Some(0.91),
                source_attribution: Some("fixture".to_string()),
                created_at: Utc::now(),
                attrs: BTreeMap::new(),
            }],
            "case-1",
            source_id,
        )
        .unwrap();
    TimelineRepo::new(&source_conn)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-1".to_string()),
                source_object_id: "file-1".to_string(),
                event_type: "FILE_MODIFIED".to_string(),
                timestamp: Utc::now(),
                title: format!("{title} modified"),
                description: "fixture".to_string(),
                parser_id: Some("fixture.timeline".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.82),
                source_attribution: Some("modified_at".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&source_conn)
        .unwrap()
        .unwrap();
    persistence_source::store::replace_source_generation(
        &store,
        source_id,
        "correlation-fixture",
        &"a".repeat(64),
    )
    .unwrap();
    test_support::mark_source_projection_complete(&source_conn, source_id);
}

#[test]
fn rebuild_checks_all_sources_before_cache_writes_and_honors_cancellation() {
    use std::sync::atomic::AtomicBool;
    let root = tempfile::tempdir().unwrap();
    let conn = setup_case_db_without_source();
    let case = CaseId("case-1".into());
    register_source(&conn, &case, "absent");
    register_source(&conn, &case, "available");
    insert_source_correlation_fixture(root.path(), "available", "alpha");
    let rebuild = |cancel| {
        rebuild_correlation_snapshot_for_case(&conn, root.path(), &case, &AtomicBool::new(cancel))
    };
    assert!(matches!(rebuild(true), Err(CorrelationError::Cancelled)));
    assert!(rebuild(false).is_err());
    let source = persistence_source::SourceReadSession::open_registered(
        &conn,
        root.path(),
        &DataSourceId("available".into()),
    )
    .unwrap();
    assert!(
        persistence_source::repositories::get_correlation_snapshot_cache(&source, &case.0)
            .unwrap()
            .is_none()
    );
    drop(source);
    insert_source_correlation_fixture(root.path(), "absent", "beta");
    rebuild(false).unwrap();
    assert_eq!(
        get_correlation_snapshot_read_only_for_case(&conn, root.path(), &case)
            .unwrap()
            .lead_count,
        2
    );
}

#[test]
fn case_correlation_scopes_duplicate_local_ids_by_data_source() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = setup_case_db_without_source();
    let case_id = CaseId("case-1".to_string());
    register_source(&case_conn, &case_id, "ds-a");
    register_source(&case_conn, &case_id, "ds-b");
    insert_source_correlation_fixture(tmp.path(), "ds-a", "alpha");
    insert_source_correlation_fixture(tmp.path(), "ds-b", "beta");

    let snapshot =
        get_correlation_snapshot_read_only_for_case(&case_conn, tmp.path(), &case_id).unwrap();

    let visibility =
        crate::case_projection_service::publication::visibility(&case_conn, tmp.path(), &case_id.0)
            .unwrap();
    let mut totals = CorrelationOverviewAccumulator::default();
    for source in
        source_kernel::source_db::ready_source_reads(&case_conn, tmp.path(), &case_id).unwrap()
    {
        let (_, source_conn) = source.unwrap();
        totals.add_source(&source_conn, visibility).unwrap();
    }
    let overview = totals.finish();
    assert_eq!(overview.node_count, snapshot.node_count);
    assert_eq!(overview.edge_count, snapshot.edge_count);
    assert_eq!(overview.cluster_count, snapshot.cluster_count);
    assert_eq!(overview.lead_count, snapshot.lead_count);
    assert_eq!(overview.family_coverage, snapshot.family_coverage);
    assert_eq!(snapshot.lead_count, 2);
    assert!(snapshot
        .leads
        .iter()
        .any(|lead| lead.primary_file_id == "ds:ds-a:file-1"));
    assert!(snapshot
        .leads
        .iter()
        .any(|lead| lead.primary_file_id == "ds:ds-b:file-1"));
    assert!(snapshot
        .nodes
        .iter()
        .any(|node| node.id == "file:ds:ds-a:file-1"));
    assert!(snapshot
        .nodes
        .iter()
        .any(|node| node.id == "file:ds:ds-b:file-1"));
    assert!(snapshot
        .edges
        .iter()
        .all(|edge| edge.id.starts_with("ds:ds-a:") || edge.id.starts_with("ds:ds-b:")));
}

#[test]
fn correlation_snapshot_groups_artifact_and_timeline_by_source_object() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-1",
        "C:/Windows/System32/cmd.exe",
        true,
    );
    insert_artifact(
        &conn.connection,
        "artifact-1",
        "Prefetch",
        Some("file-1"),
        BTreeMap::new(),
    );
    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-1".to_string()),
                source_object_id: "file-1".to_string(),
                event_type: "FILE_MODIFIED".to_string(),
                timestamp: Utc::now(),
                title: "File modified".to_string(),
                description: "MACB projection".to_string(),
                parser_id: Some("fixture.timeline".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.82),
                source_attribution: Some("modified_at".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert_eq!(snapshot.cluster_count, 1);
    assert_eq!(snapshot.lead_count, 1);
    assert!(snapshot.node_count >= 3);
    assert!(snapshot.edge_count >= 3);
    assert_eq!(snapshot.leads[0].confidence, CorrelationConfidence::Direct);
    assert_eq!(snapshot.leads[0].primary_file_id, "file-1");
    assert!(snapshot.leads[0].summary.contains("痕迹记录"));
    assert!(snapshot.nodes.iter().any(|node| {
        node.kind == CorrelationNodeKind::File && node.badges.iter().any(|badge| badge == "deleted")
    }));
    assert!(
        snapshot.clusters[0]
            .provenance
            .iter()
            .any(|item| item.source_kind == "artifact"
                && item.producer.as_deref() == Some("prefetch"))
    );
}

#[test]
fn correlation_snapshot_matches_lnk_target_path_to_file() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-lnk",
        "C:/Users/Admin/Desktop/cmd.lnk",
        false,
    );
    insert_file(
        &conn.connection,
        "file-cmd",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/cmd.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk",
        "LNK",
        Some("file-lnk"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-cmd")
        .unwrap();

    assert_eq!(lead.primary_file_id, "file-cmd");
    assert_eq!(lead.confidence, CorrelationConfidence::Direct);
    assert!(lead.summary.contains("路径"));
    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-lnk"
            && edge.to_node_id == "file:file-cmd"
    }));
    let edge = persistence_source::repositories::GraphRepo::new(&conn.connection)
        .find_edge_by_id("correlates_with:artifact-lnk:file-cmd")
        .unwrap()
        .unwrap();
    let provenance: serde_json::Value =
        serde_json::from_str(edge.provenance.as_deref().unwrap()).unwrap();
    assert_eq!(provenance["source_parser"], "lnk");
    assert_eq!(provenance["parser_version"], "1.0.0");
    let typed =
        domain::graph::GraphProvenance::decode(edge.provenance.as_deref().unwrap()).unwrap();
    assert_eq!(typed.schema_version, Some(1));
    assert_eq!(
        typed.kind,
        Some(domain::graph::GraphProvenanceKind::CorrelationRule)
    );
    assert!(typed.source_rule_id.is_none());
}

#[test]
fn correlation_snapshot_matches_registry_value_path_to_file() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-reg",
        "C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "data".to_string(),
        Value::String(
            "\"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -nop".to_string(),
        ),
    );
    insert_artifact(
        &conn.connection,
        "artifact-reg",
        "RegistryValue",
        Some("registry-hive"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-reg"
            && edge.to_node_id == "file:file-reg"
    }));
}

#[test]
fn correlation_snapshot_matches_recycle_bin_original_path_to_deleted_file() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-deleted",
        "C:/Users/Admin/Desktop/secrets.txt",
        true,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "original_path".to_string(),
        Value::String("C:/Users/Admin/Desktop/secrets.txt".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-rb",
        "RecycleBin",
        Some("recycle-i"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::RecoveredOriginalPath
            && edge.from_node_id == "artifact:artifact-rb"
            && edge.to_node_id == "file:file-deleted"
    }));
}

#[test]
fn correlation_snapshot_matches_prefetch_executable_name_to_file_name() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-cmd",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "executable".to_string(),
        Value::String("CMD.EXE".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-pf",
        "Prefetch",
        Some("pf-file"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let edge = snapshot
        .edges
        .iter()
        .find(|edge| {
            edge.from_node_id == "artifact:artifact-pf"
                && edge.kind == CorrelationEdgeKind::NameMatch
        })
        .unwrap();

    assert_eq!(edge.kind, CorrelationEdgeKind::NameMatch);
    assert_eq!(edge.confidence, CorrelationConfidence::Strong);
}

#[test]
fn correlation_snapshot_rule_group_uses_related_timeline_as_context() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-payload",
        "C:/Temp/payload.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "targetPath".to_string(),
        Value::String("C:/Temp/payload.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-download",
        "BrowserDownload",
        Some("browser-db"),
        attrs,
    );

    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-download".to_string()),
                source_object_id: "file-payload".to_string(),
                event_type: "FILE_CREATED".to_string(),
                timestamp: Utc::now(),
                title: "payload.exe created".to_string(),
                description: "download landed".to_string(),
                parser_id: Some("fixture.timeline".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.8),
                source_attribution: Some("created_at".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let cluster = snapshot
        .clusters
        .iter()
        .find(|item| item.id == "cluster:rules:file-payload")
        .unwrap();

    assert_eq!(cluster.timeline_count, 1);
    assert!(cluster
        .edge_ids
        .iter()
        .any(|item| item.contains("rule-timeline")));
    assert!(snapshot.edges.iter().any(|edge| {
        edge.id.contains("rule-timeline")
            && edge.to_node_id == "file:file-payload"
            && edge.kind == CorrelationEdgeKind::TemporalContext
    }));
}

#[test]
fn correlation_snapshot_matches_jumplist_target_path_to_file() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-report",
        "C:/Users/Admin/Documents/report.docx",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Users/Admin/Documents/report.docx".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-jumplist",
        "JumpList",
        Some("jumplist-file"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-jumplist"
            && edge.to_node_id == "file:file-report"
    }));
}

#[test]
fn correlation_snapshot_adds_proximity_timeline_signal_for_browser_download() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-payload",
        "C:/Temp/payload.exe",
        false,
    );
    insert_file(
        &conn.connection,
        "file-history",
        "C:/Users/Admin/AppData/Local/Edge/User Data/Default/History",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "targetPath".to_string(),
        Value::String("C:/Temp/payload.exe".to_string()),
    );
    attrs.insert(
        "startTime".to_string(),
        Value::String("2026-06-12T10:00:00Z".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-download-proximity",
        "BrowserDownload",
        Some("file-history"),
        attrs,
    );

    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-near-download".to_string()),
                source_object_id: "other-file".to_string(),
                event_type: "FILE_CREATED".to_string(),
                timestamp: chrono::DateTime::parse_from_rfc3339("2026-06-12T10:05:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                title: "payload created".to_string(),
                description: "nearby timeline".to_string(),
                parser_id: Some("fixture.timeline".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.75),
                source_attribution: Some("C:/Temp/payload.exe".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-payload")
        .unwrap();

    assert!(lead
        .match_signals
        .iter()
        .any(|item| item.contains("邻近时间线命中 FILE_CREATED")));
}

#[test]
fn correlation_snapshot_adds_proximity_timeline_signal_for_email_message() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-triage",
        "C:/Cases/triage.csv",
        false,
    );
    insert_file(
        &conn.connection,
        "file-mail",
        "C:/Users/Admin/Documents/incident-response.eml",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "attachments".to_string(),
        Value::Array(vec![Value::String("triage.csv".to_string())]),
    );
    attrs.insert(
        "subject".to_string(),
        Value::String("Initial triage notes".to_string()),
    );
    attrs.insert(
        "sentAt".to_string(),
        Value::String("2026-06-12T11:00:00Z".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-email-proximity",
        "EmailMessage",
        Some("file-mail"),
        attrs,
    );

    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-near-email".to_string()),
                source_object_id: "other-file".to_string(),
                event_type: "REPORT_UPDATED".to_string(),
                timestamp: chrono::DateTime::parse_from_rfc3339("2026-06-12T11:10:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                title: "Initial triage notes".to_string(),
                description: "triage.csv refreshed".to_string(),
                parser_id: Some("timeline.note".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.72),
                source_attribution: Some("C:/Cases/triage.csv".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-triage")
        .unwrap();

    assert!(lead
        .match_signals
        .iter()
        .any(|item| item.contains("邻近时间线命中 REPORT_UPDATED")));
}

#[test]
fn correlation_snapshot_adds_proximity_timeline_signal_for_browser_history() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-browser-cache",
        "C:/Users/Admin/AppData/Local/Edge/User Data/Default/History",
        false,
    );
    insert_file(
        &conn.connection,
        "file-report",
        "C:/Cases/browser-incident-report.docx",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "url".to_string(),
        Value::String("https://intranet.local/reports/browser-incident-report".to_string()),
    );
    attrs.insert(
        "title".to_string(),
        Value::String("browser-incident-report.docx draft".to_string()),
    );
    attrs.insert(
        "visitTime".to_string(),
        Value::String("2026-06-12T12:00:00Z".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-browser-history-proximity",
        "BrowserHistory",
        Some("file-browser-cache"),
        attrs,
    );

    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-near-browser-history".to_string()),
                source_object_id: "other-file".to_string(),
                event_type: "REPORT_OPENED".to_string(),
                timestamp: chrono::DateTime::parse_from_rfc3339("2026-06-12T12:15:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                title: "browser-incident-report.docx draft".to_string(),
                description: "C:/Cases/browser-incident-report.docx opened".to_string(),
                parser_id: Some("timeline.note".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.78),
                source_attribution: Some("C:/Cases/browser-incident-report.docx".to_string()),
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-report")
        .unwrap();

    assert_eq!(lead.confidence, CorrelationConfidence::Strong);
    assert!(lead
        .match_signals
        .iter()
        .any(|item| item.contains("BrowserHistory 标题或 URL 命中文件名")));
    assert!(lead
        .match_signals
        .iter()
        .any(|item| item.contains("邻近时间线命中 REPORT_OPENED")));
}

// ── Cache tests ──

#[test]
fn cached_snapshot_matches_recomputed() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-1",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/cmd.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk",
        "LNK",
        Some("file-lnk"),
        attrs,
    );

    let first = get_correlation_snapshot(&conn.connection).unwrap();

    let second = get_correlation_snapshot(&conn.connection).unwrap();
    let read_only = get_correlation_snapshot_read_only(&conn.connection).unwrap();

    assert_eq!(first.nodes.len(), second.nodes.len());
    assert_eq!(first.edges.len(), second.edges.len());
    assert_eq!(first.clusters.len(), second.clusters.len());
    assert_eq!(first.leads.len(), second.leads.len());
    assert_eq!(first.node_count, second.node_count);
    assert_eq!(first.edge_count, second.edge_count);
    assert_eq!(first.cluster_count, second.cluster_count);
    assert_eq!(first.lead_count, second.lead_count);
    assert_eq!(first.node_count, read_only.node_count);
    assert_eq!(first.edge_count, read_only.edge_count);
    assert_eq!(first.cluster_count, read_only.cluster_count);
    assert_eq!(first.lead_count, read_only.lead_count);

    let first_ids: BTreeSet<_> = first.nodes.iter().map(|n| n.id.clone()).collect();
    let second_ids: BTreeSet<_> = second.nodes.iter().map(|n| n.id.clone()).collect();
    assert_eq!(first_ids, second_ids);
}

#[test]
fn cache_invalidates_on_new_import() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-1",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/cmd.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk",
        "LNK",
        Some("file-lnk"),
        attrs,
    );

    // Populate cache
    let first = get_correlation_snapshot(&conn.connection).unwrap();
    assert!(first.node_count > 0);

    // Verify cache row exists
    let cached_hash =
        persistence_source::test_fixtures::correlation_cache(&conn.connection, "case-1")
            .unwrap()
            .unwrap()
            .artifact_hash;
    assert!(!cached_hash.is_empty());

    // Simulate new data source import by invalidating the cache
    invalidate_correlation_cache(&conn.connection, "case-1").unwrap();

    // Verify cache is cleared
    let cached =
        persistence_source::test_fixtures::correlation_cache(&conn.connection, "case-1").unwrap();
    assert!(cached.is_none(), "cache should be empty after invalidation");

    // Next call should recompute (not return from cache)
    let second = get_correlation_snapshot(&conn.connection).unwrap();
    assert_eq!(second.node_count, first.node_count);

    // Cache should be repopulated
    let repopulated =
        persistence_source::test_fixtures::correlation_cache(&conn.connection, "case-1")
            .unwrap()
            .unwrap()
            .artifact_hash;
    assert!(!repopulated.is_empty());
}

#[test]
fn cache_refresh_includes_new_artifacts_and_preserves_existing_relations() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-lnk",
        "C:/Users/Admin/Desktop/cmd.lnk",
        false,
    );
    insert_file(
        &conn.connection,
        "file-cmd",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    // First artifact: LNK pointing to cmd.exe
    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/cmd.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk",
        "LNK",
        Some("file-lnk"),
        attrs,
    );

    // Build initial snapshot (and cache)
    let initial = get_correlation_snapshot(&conn.connection).unwrap();
    let initial_node_count = initial.node_count;
    let initial_edge_count = initial.edge_count;
    assert!(initial_node_count > 0);

    // Add a new LNK artifact (different file target)
    insert_file(
        &conn.connection,
        "file-lnk-2",
        "C:/Users/Admin/Desktop/powershell.lnk",
        false,
    );
    insert_file(
        &conn.connection,
        "file-powershell",
        "C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
        false,
    );
    let mut attrs2 = BTreeMap::new();
    attrs2.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk-2",
        "LNK",
        Some("file-lnk-2"),
        attrs2,
    );

    let updated = get_correlation_snapshot(&conn.connection).unwrap();

    // Should have more nodes and edges than the initial snapshot
    assert!(
        updated.node_count > initial_node_count,
        "expected updated node_count {} > initial {}",
        updated.node_count,
        initial_node_count
    );
    assert!(
        updated.edge_count > initial_edge_count,
        "expected updated edge_count {} > initial {}",
        updated.edge_count,
        initial_edge_count
    );

    // Both artifacts' nodes should be present
    assert!(updated
        .nodes
        .iter()
        .any(|n| n.id == "artifact:artifact-lnk"));
    assert!(updated
        .nodes
        .iter()
        .any(|n| n.id == "artifact:artifact-lnk-2"));

    // The new LNK artifact should have generated a PathMatch edge to powershell.exe
    assert!(updated.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-lnk-2"
            && edge.to_node_id == "file:file-powershell"
    }));

    // Original data is preserved
    assert!(updated.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-lnk"
            && edge.to_node_id == "file:file-cmd"
    }));
}

#[test]
fn second_call_reuses_cached_snapshot() {
    let conn = setup_case_db();

    // Insert a modest number of artifacts and files to make the first call non-trivial
    for i in 0..10 {
        insert_file(
            &conn.connection,
            &format!("file-{i}"),
            &format!("C:/Test/file{i}.exe"),
            false,
        );
    }
    for i in 0..10 {
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "target_path".to_string(),
            Value::String(format!("C:/Test/file{i}.exe")),
        );
        insert_artifact(
            &conn.connection,
            &format!("artifact-lnk-{i}"),
            "LNK",
            Some(&format!("file-{i}")),
            attrs,
        );
    }

    // First call: populate cache
    let first = get_correlation_snapshot(&conn.connection).unwrap();
    let stored_before =
        persistence_source::test_fixtures::correlation_cache(&conn.connection, "case-1")
            .unwrap()
            .unwrap()
            .snapshot_json;

    std::thread::sleep(std::time::Duration::from_millis(2));
    let second = get_correlation_snapshot(&conn.connection).unwrap();
    let stored_after =
        persistence_source::test_fixtures::correlation_cache(&conn.connection, "case-1")
            .unwrap()
            .unwrap()
            .snapshot_json;

    assert_eq!(
        stored_after, stored_before,
        "cache hit must not rewrite the stored snapshot"
    );
    assert_eq!(second.node_count, first.node_count);
    assert_eq!(second.edge_count, first.edge_count);
}

fn artifact_dto(artifact_type: &str, attrs: BTreeMap<String, Value>) -> ArtifactRow {
    ArtifactRow {
        id: format!("dto-{artifact_type}"),
        artifact_type: artifact_type.to_string(),
        title: format!("{artifact_type} dto"),
        summary: "fixture".to_string(),
        source_object_id: None,
        extractor_id: None,
        extractor_version: None,
        confidence: None,
        source_attribution: None,
        created_at: String::new(),
        attrs,
        evidence_ref: None,
        origin: None,
        source_ref: None,
    }
}

#[test]
fn artifact_family_maps_all_registry_families_to_registry() {
    let dto = |artifact_type: &str| artifact_dto(artifact_type, BTreeMap::new());
    assert_eq!(
        artifact_family(&dto("RegistrySamUser")),
        Some("Registry".to_string())
    );
    assert_eq!(
        artifact_family(&dto("RegistryUserAssist")),
        Some("Registry".to_string())
    );
    assert_eq!(
        artifact_family(&dto("RegistryShutdownTime")),
        Some("Registry".to_string())
    );
    assert_eq!(
        artifact_family(&dto("RegistryValue")),
        Some("Registry".to_string())
    );
    // Non-registry families stay unchanged.
    assert_eq!(
        artifact_family(&dto("Prefetch")),
        Some("Prefetch".to_string())
    );
    assert_eq!(artifact_family(&dto("LNK")), Some("LNK".to_string()));
}

#[test]
fn artifact_family_maps_linux_types_to_linux_families() {
    let dto = |artifact_type: &str| artifact_dto(artifact_type, BTreeMap::new());
    let cases = [
        ("LinuxJournal", "LinuxJournal"),
        ("LinuxWtmp", "LinuxWtmp"),
        ("LinuxSudoEvent", "LinuxSudo"),
        ("LinuxCronJob", "LinuxCron"),
        ("LinuxBashCommand", "LinuxShellCommand"),
        ("LinuxAptEvent", "LinuxPackage"),
        ("LinuxSystemConfig", "LinuxSystemConfig"),
        ("LinuxWebSite", "LinuxWeb"),
        ("LinuxWebAccessLog", "LinuxWeb"),
        ("LinuxWebErrorLog", "LinuxWeb"),
        ("LinuxWebFinding", "LinuxWeb"),
        ("LinuxMysqlConfig", "LinuxMysql"),
        ("LinuxMysqlLogEntry", "LinuxMysql"),
        ("LinuxMysqlFinding", "LinuxMysql"),
    ];
    for (artifact_type, expected) in cases {
        assert_eq!(
            artifact_family(&dto(artifact_type)),
            Some(expected.to_string()),
            "artifact type {artifact_type} should derive family {expected}"
        );
    }
    // Text-log fallback lines share the LinuxJournal type but carry `logKind`;
    // they derive the separate LinuxTextLog family instead.
    let mut attrs = BTreeMap::new();
    attrs.insert("logKind".to_string(), Value::String("auth".to_string()));
    assert_eq!(
        artifact_family(&artifact_dto("LinuxJournal", attrs)),
        Some("LinuxTextLog".to_string())
    );
}

#[test]
fn correlation_groups_registry_sam_and_timeline_into_registry_family() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-sam",
        "C:/Windows/System32/config/SAM",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "subjectSid".to_string(),
        Value::String("S-1-5-21-1-2-3-1001".to_string()),
    );
    attrs.insert(
        "subjectUsername".to_string(),
        Value::String("alice".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-sam",
        "RegistrySamUser",
        Some("file-sam"),
        attrs,
    );

    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-sam-login".to_string()),
                source_object_id: "file-sam".to_string(),
                event_type: "REGISTRY_SAM_LAST_LOGIN".to_string(),
                timestamp: Utc::now(),
                title: "SAM last login".to_string(),
                description: "alice logged in".to_string(),
                parser_id: Some("registry.sam.v1".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.85),
                source_attribution: None,
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.primary_file_id == "file-sam")
        .unwrap();
    assert!(lead.families.iter().any(|f| f == "Registry"));
    assert!(lead.summary.contains("痕迹记录"));
}

#[test]
fn correlation_snapshot_matches_linux_journal_executable_to_file() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-journal",
        "[P1]/var/log/journal/9f2/system.journal",
        false,
    );
    insert_file(&conn.connection, "file-sshd", "[P1]/usr/sbin/sshd", false);

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "executable".to_string(),
        Value::String("/usr/sbin/sshd".to_string()),
    );
    attrs.insert(
        "timestamp".to_string(),
        Value::String("2026-09-10T08:00:00Z".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-journal",
        "LinuxJournal",
        Some("file-journal"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::PathMatch
            && edge.from_node_id == "artifact:artifact-journal"
            && edge.to_node_id == "file:file-sshd"
    }));
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-sshd")
        .unwrap();
    assert_eq!(lead.confidence, CorrelationConfidence::Direct);
    assert!(lead.families.iter().any(|family| family == "LinuxJournal"));
    let coverage = snapshot
        .family_coverage
        .iter()
        .find(|item| item.family == "LinuxJournal")
        .unwrap();
    assert_eq!(coverage.status, CorrelationCoverageStatusDto::Covered);
    // Unobserved Linux families stay out of the coverage view.
    assert!(snapshot
        .family_coverage
        .iter()
        .all(|item| item.family == "LinuxJournal" || !item.family.starts_with("Linux")));
}

#[test]
fn correlation_snapshot_matches_linux_cron_absolute_command_to_file() {
    let conn = setup_case_db();
    insert_file(&conn.connection, "file-crontab", "[P1]/etc/crontab", false);
    insert_file(
        &conn.connection,
        "file-backup",
        "[P1]/usr/local/bin/backup.sh",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "command".to_string(),
        Value::String("/usr/local/bin/backup.sh --full".to_string()),
    );
    attrs.insert(
        "schedule".to_string(),
        Value::String("0 3 * * *".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-cron",
        "LinuxCronJob",
        Some("file-crontab"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let edge = snapshot
        .edges
        .iter()
        .find(|edge| {
            edge.from_node_id == "artifact:artifact-cron" && edge.to_node_id == "file:file-backup"
        })
        .unwrap();

    assert_eq!(edge.kind, CorrelationEdgeKind::PathMatch);
    assert_eq!(edge.confidence, CorrelationConfidence::Strong);
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-backup")
        .unwrap();
    assert!(lead.families.iter().any(|family| family == "LinuxCron"));
}

#[test]
fn correlation_snapshot_matches_linux_sudo_bare_command_to_file_name() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-authlog",
        "[P1]/var/log/auth.log",
        false,
    );
    insert_file(&conn.connection, "file-vim", "[P1]/usr/bin/vim", false);

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "command".to_string(),
        Value::String("vim /etc/shadow".to_string()),
    );
    attrs.insert("user".to_string(), Value::String("alice".to_string()));
    attrs.insert(
        "timestamp".to_string(),
        Value::String("2026-09-10T09:00:00Z".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-sudo",
        "LinuxSudoEvent",
        Some("file-authlog"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();
    let edge = snapshot
        .edges
        .iter()
        .find(|edge| {
            edge.from_node_id == "artifact:artifact-sudo"
                && edge.kind == CorrelationEdgeKind::NameMatch
        })
        .unwrap();

    assert_eq!(edge.to_node_id, "file:file-vim");
    assert_eq!(edge.confidence, CorrelationConfidence::Weak);
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.id == "lead:rules:file-vim")
        .unwrap();
    assert!(lead.families.iter().any(|family| family == "LinuxSudo"));
}

#[test]
fn correlation_snapshot_splits_text_log_fallback_into_text_log_family() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-syslog",
        "[P1]/var/log/syslog",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert("logKind".to_string(), Value::String("log".to_string()));
    attrs.insert(
        "message".to_string(),
        Value::String("sshd[812]: Accepted password for alice".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-textlog",
        "LinuxJournal",
        Some("file-syslog"),
        attrs,
    );
    TimelineRepo::new(&conn.connection)
        .insert_batch_with_case(
            &[TimelineEvent {
                id: TimelineEventId("timeline-textlog".to_string()),
                source_object_id: "file-syslog".to_string(),
                event_type: "linux.text_log".to_string(),
                timestamp: Utc::now(),
                title: "syslog line".to_string(),
                description: "Accepted password for alice".to_string(),
                parser_id: Some("linux.text_log".to_string()),
                parser_version: Some("1.0.0".to_string()),
                confidence: Some(0.8),
                source_attribution: None,
                attrs: BTreeMap::new(),
            }],
            "case-1",
        )
        .unwrap();

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    // The sourceObjectId bridge links artifact and timeline on the same file.
    assert!(snapshot.edges.iter().any(|edge| {
        edge.kind == CorrelationEdgeKind::SharedSourceObject
            && edge.from_node_id == "artifact:artifact-textlog"
            && edge.to_node_id == "timeline:timeline-textlog"
    }));
    let lead = snapshot
        .leads
        .iter()
        .find(|item| item.primary_file_id == "file-syslog")
        .unwrap();
    assert!(lead.families.iter().any(|family| family == "LinuxTextLog"));
    assert!(!lead.families.iter().any(|family| family == "LinuxJournal"));
    let coverage = snapshot
        .family_coverage
        .iter()
        .find(|item| item.family == "LinuxTextLog")
        .unwrap();
    assert_eq!(coverage.status, CorrelationCoverageStatusDto::Covered);
    assert!(snapshot
        .family_coverage
        .iter()
        .all(|item| item.family != "LinuxJournal"));
}

#[test]
fn correlation_family_coverage_keeps_windows_baseline_without_linux_artifacts() {
    let conn = setup_case_db();
    insert_file(
        &conn.connection,
        "file-lnk",
        "C:/Users/Admin/Desktop/cmd.lnk",
        false,
    );
    insert_file(
        &conn.connection,
        "file-cmd",
        "C:/Windows/System32/cmd.exe",
        false,
    );

    let mut attrs = BTreeMap::new();
    attrs.insert(
        "target_path".to_string(),
        Value::String("C:/Windows/System32/cmd.exe".to_string()),
    );
    insert_artifact(
        &conn.connection,
        "artifact-lnk",
        "LNK",
        Some("file-lnk"),
        attrs,
    );

    let snapshot = get_correlation_snapshot(&conn.connection).unwrap();

    assert_eq!(snapshot.family_coverage.len(), 8);
    assert!(snapshot
        .family_coverage
        .iter()
        .all(|item| !item.family.starts_with("Linux")));
}
