use super::*;
use domain::evidence_lineage::{AssertionSemanticVersion, EvidenceKind, EvidenceRef};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo, source_revision_repo::SourceRevisionRepo,
};

pub(super) fn report_facts(
    connection: &rusqlite::Connection,
    id: &str,
) -> Vec<AssertionSemanticVersion> {
    connection
        .prepare(
            "SELECT version_json FROM provenance_assertion_versions
             WHERE json_extract(version_json,'$.definition.subject.reportId')=?1
             ORDER BY ledger_sequence",
        )
        .unwrap()
        .query_map([id], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
        .collect()
}

pub(super) fn register_report(
    connection: &rusqlite::Connection,
    selected: &ExportReportRequest,
    id: &str,
) {
    persistence_sqlite::repositories::report_repo::ReportRepo::new(connection)
        .insert(
            &persistence_sqlite::repositories::report_repo::ReportRecord {
                id: id.into(),
                case_id: selected.case_id.clone(),
                template_id: "structured-summary".into(),
                file_name: format!("report-{id}.json"),
                created_by: "test".into(),
                status: "running".into(),
                progress: Some(50),
                created_at: chrono::Utc::now().to_rfc3339(),
                request_json: serde_json::to_string(selected).unwrap(),
                error_code: None,
                error_message: None,
                file_size: None,
                sha256: None,
            },
        )
        .unwrap();
}

#[test]
fn unfinished_report_preserves_every_publication_table() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let selected = request(&active.meta, ReportFormatDto::Json);
    let context = ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    };
    let id = uuid::Uuid::new_v4().to_string();
    register_report(&connection, &selected, &id);
    let mut lineage =
        super::super::lineage::ReportLineage::new(&active.case_root.join("reports"), &id).unwrap();
    let document = super::super::document::load(&context, Some((&id, &mut lineage))).unwrap();
    let tables = [
        "provenance_assertion_versions",
        "provenance_assertion_heads",
        "provenance_assertion_head_history",
        "evidence_support_links",
        "lineage_evidence_refs",
        "audit_log",
        "forensic_ledger",
    ];
    let counts = || {
        tables.map(|table| {
            connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get::<_, u64>(0)
                })
                .unwrap()
        })
    };
    let before = counts();
    let tx =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let (tx, _) = lineage
        .publish(tx, &context, &id, 10, &"a".repeat(64), &document)
        .unwrap();
    drop(tx);
    assert_eq!(counts(), before);
    assert!(report_facts(&connection, &id).is_empty());
}

#[test]
fn report_scope_freezes_only_actual_selected_artifacts_and_their_parent_files() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let mut selected = request(&active.meta, ReportFormatDto::Json);
    selected.scope.hardware = false;
    selected.scope.browsers = false;
    selected.scope.email = false;
    let context = |selected| ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: selected,
        cancel: &cancel,
    };
    let exported = export_report_for_case(context(&selected)).unwrap();
    let facts = report_facts(&connection, &exported.id);
    let root = facts
        .iter()
        .find(|fact| fact.definition().predicate == "report-document")
        .unwrap();
    assert_eq!(root.definition().payload["inputRecords"], 6);
    assert_eq!(
        root.definition().payload["fileSha256"],
        exported.sha256.as_deref().unwrap()
    );
    assert_eq!(
        root.definition().payload["scope"],
        serde_json::to_value(&selected.scope).unwrap()
    );
    let inputs = facts
        .iter()
        .filter(|fact| fact.definition().predicate == "report-input-page")
        .flat_map(|fact| &fact.definition().fixed_inputs)
        .collect::<Vec<_>>();
    assert_eq!(
        inputs
            .iter()
            .filter(|input| input.kind() == EvidenceKind::Artifact)
            .count(),
        6
    );
    assert_eq!(
        inputs
            .iter()
            .filter(|input| input.kind() == EvidenceKind::File)
            .count(),
        1
    );
    let source = DataSourceRepo::new(&connection)
        .find_by_case(&active.meta.id)
        .unwrap()
        .remove(0)
        .id;
    let receipt = analysis_core::analysis_service::current_artifacts_receipt(
        &connection,
        &active.meta.id,
        &source,
    )
    .unwrap();
    let native =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &connection,
        )
        .confirmed_snapshot(&active.meta.id.0, receipt.id())
        .unwrap()
        .unwrap();
    let assertion = EvidenceLineageRepo::new(&connection)
        .analysis_output_assertion(&native)
        .unwrap()
        .unwrap();
    assert!(inputs.contains(&&assertion));
    assert!(facts.iter().all(|fact| fact
        .definition()
        .fixed_inputs
        .iter()
        .all(|input| input.kind() != EvidenceKind::Receipt)));
    let mut empty_selection = selected.clone();
    empty_selection.scope.operating_system = false;
    let empty = export_report_for_case(context(&empty_selection)).unwrap();
    let facts = report_facts(&connection, &empty.id);
    assert_eq!(facts.len(), 2);
    let group = facts
        .iter()
        .find(|fact| fact.definition().predicate == "report-source-inputs")
        .unwrap();
    assert_eq!(group.definition().payload["inputRecords"], 0);
    assert!(group.definition().fixed_inputs.contains(&assertion));
}

#[test]
fn source_revision_change_rejects_frozen_report_inputs_and_preserves_history() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let selected = request(&active.meta, ReportFormatDto::Json);
    let context = ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    };
    let completed = export_report_for_case(ReportExportContext { ..context }).unwrap();
    let historical = report_facts(&connection, &completed.id);
    register_report(&connection, &selected, "changed-source");
    let mut pending = super::super::lineage::ReportLineage::new(
        &active.case_root.join("reports"),
        "changed-source",
    )
    .unwrap();
    let document =
        super::super::document::load(&context, Some(("changed-source", &mut pending))).unwrap();
    let source = pending.scopes[0].source().clone();
    let revisions = SourceRevisionRepo::new(&connection);
    let (_, mut content) = revisions
        .current(&source.case_id, &source.source_id)
        .unwrap();
    content.metadata_identity = Some("new-observed-metadata".into());
    revisions
        .bind(&source.case_id, &source.source_id, &content, true)
        .unwrap();
    let tx =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    assert!(matches!(
        pending.publish(tx, &context, "changed-source", 10, &"a".repeat(64), &document),
        Err(ReportError::Lineage(
            persistence_sqlite::repositories::evidence_lineage_repo::LineageRepoError::StaleRevision
        ))
    ));
    assert!(report_facts(&connection, "changed-source").is_empty());
    let repo = EvidenceLineageRepo::new(&connection);
    for fact in &historical {
        assert!(!repo
            .availability(&EvidenceRef::assertion(fact.identity().clone()).unwrap())
            .unwrap()
            .is_available());
        assert_eq!(
            repo.version(&active.meta.id.0, fact.identity().version_id())
                .unwrap()
                .unwrap()
                .version,
            *fact
        );
    }
}

#[test]
fn every_report_root_depends_on_all_selected_source_revisions() {
    let (_root, active) = imported_case_with_sources(2);
    let connection = active.connection().unwrap();
    let selected = request(&active.meta, ReportFormatDto::Json);
    let exported = export_report_for_case(ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    })
    .unwrap();
    let facts = report_facts(&connection, &exported.id);
    let roots = facts
        .iter()
        .filter(|fact| fact.definition().predicate == "report-document")
        .collect::<Vec<_>>();
    assert_eq!(roots.len(), 2);
    let repo = EvidenceLineageRepo::new(&connection);
    for root in &roots {
        assert_eq!(root.definition().payload["inputSources"], 2);
        assert!(repo
            .availability(&EvidenceRef::assertion(root.identity().clone()).unwrap())
            .unwrap()
            .is_available());
    }
    let changed = roots[1].definition().subject.source().unwrap();
    let revisions = SourceRevisionRepo::new(&connection);
    let (_, mut content) = revisions
        .current(&changed.case_id, &changed.source_id)
        .unwrap();
    content.metadata_identity = Some("changed-second-source-metadata".into());
    revisions
        .bind(&changed.case_id, &changed.source_id, &content, true)
        .unwrap();
    for root in roots {
        assert!(!repo
            .availability(&EvidenceRef::assertion(root.identity().clone()).unwrap())
            .unwrap()
            .is_available());
    }
}
