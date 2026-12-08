use super::*;
use domain::evidence_lineage::{AssertionSemanticVersion, EvidenceKind, EvidenceRef};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo, source_revision_repo::SourceRevisionRepo,
};

fn report_facts(connection: &rusqlite::Connection, id: &str) -> Vec<AssertionSemanticVersion> {
    connection
        .prepare(
            "SELECT version_json FROM provenance_assertion_versions
         WHERE json_extract(version_json,'$.definition.subject.reportId')=?1",
        )
        .unwrap()
        .query_map([id], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
        .collect()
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
    let exported = export_report_for_case(ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &cancel,
    })
    .unwrap();
    let facts = report_facts(&connection, &exported.id);
    let root = facts
        .iter()
        .find(|version| version.definition().predicate == "report-document")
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
        .filter(|version| version.definition().predicate == "report-input-page")
        .flat_map(|version| &version.definition().fixed_inputs)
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
    let capability =
        persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo::new(
            &connection,
        )
        .get(&active.meta.id.0, &source.0, "artifacts")
        .unwrap()
        .unwrap();
    let receipt =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &connection,
        )
        .confirmed_snapshot(
            &active.meta.id.0,
            capability.result_receipt_id.as_deref().unwrap(),
        )
        .unwrap()
        .unwrap();
    let analysis_assertion = EvidenceLineageRepo::new(&connection)
        .analysis_output_assertion(&receipt)
        .unwrap()
        .unwrap();
    assert!(inputs.contains(&&analysis_assertion));
    assert!(facts.iter().all(|fact| fact
        .definition()
        .fixed_inputs
        .iter()
        .all(|input| { input.kind() != EvidenceKind::Receipt })));
    assert!(facts.iter().all(
        |fact| fact.definition().subject.generation() == root.definition().subject.generation()
    ));

    selected.scope.operating_system = false;
    let empty = export_report_for_case(ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &cancel,
    })
    .unwrap();
    let facts = report_facts(&connection, &empty.id);
    assert_eq!(facts.len(), 2);
    let group = facts
        .iter()
        .find(|fact| fact.definition().predicate == "report-source-inputs")
        .unwrap();
    assert_eq!(group.definition().payload["inputRecords"], 0);
    assert!(group.definition().fixed_inputs.iter().all(|input| matches!(
        input.kind(),
        EvidenceKind::SourceRevision | EvidenceKind::Assertion
    )));
    assert!(group
        .definition()
        .fixed_inputs
        .contains(&analysis_assertion));
}

#[test]
fn source_revision_change_rejects_frozen_report_inputs_and_preserves_history() {
    let (_root, active) = imported_case();
    let connection = active.connection().unwrap();
    let cancel = AtomicBool::new(false);
    let selected = request(&active.meta, ReportFormatDto::Json);
    let context = ReportExportContext {
        connection: &connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &cancel,
    };
    let completed = export_report_for_case(ReportExportContext { ..context }).unwrap();
    let historical = report_facts(&connection, &completed.id);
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
    assert!(pending.scopes[0].validate_full().is_err());
    {
        let tx = connection.unchecked_transaction().unwrap();
        assert!(pending
            .publish(
                &tx,
                &context,
                "changed-source",
                10,
                &"a".repeat(64),
                &document
            )
            .is_err());
    }
    assert!(report_facts(&connection, "changed-source").is_empty());
    let repo = EvidenceLineageRepo::new(&connection);
    for fact in &historical {
        let subject = EvidenceRef::assertion(fact.identity().clone()).unwrap();
        assert!(!repo.availability(&subject).unwrap().is_available());
        assert_eq!(
            repo.version(&active.meta.id.0, fact.identity().version_id())
                .unwrap()
                .unwrap()
                .version,
            *fact
        );
    }
    assert_eq!(
        get_report_history(&connection, &active.meta.id.0).unwrap()[0].status,
        ReportStatusDto::Completed
    );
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
    let original = roots[0].definition().subject.source().unwrap();
    let changed = roots[1].definition().subject.source().unwrap();
    assert_ne!(original, changed);
    let revisions = SourceRevisionRepo::new(&connection);
    let (_, mut content) = revisions
        .current(&changed.case_id, &changed.source_id)
        .unwrap();
    content.metadata_identity = Some("changed-second-source-metadata".into());
    revisions
        .bind(&changed.case_id, &changed.source_id, &content, true)
        .unwrap();
    for root in &roots {
        assert!(!repo
            .availability(&EvidenceRef::assertion(root.identity().clone()).unwrap())
            .unwrap()
            .is_available());
    }
    assert!(repo
        .availability(&EvidenceRef::source_revision(original.clone()).unwrap())
        .unwrap()
        .is_available());
}
