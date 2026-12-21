use super::*;
use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
        GenerationRef, ReceiptRef,
    },
    report::{lineage_logical_key, ReportArtifactWitness},
};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ReportPublication;
use persistence_sqlite::repositories::ReportSourceBinding;

struct Materials {
    binding: ReportSourceBinding,
    pages: Vec<AssertionSemanticVersion>,
    group: AssertionSemanticVersion,
    root: AssertionSemanticVersion,
}

fn assertion(
    subject: EvidenceRef,
    predicate: &str,
    index: u64,
    inputs: Vec<EvidenceRef>,
    payload: serde_json::Value,
) -> AssertionSemanticVersion {
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: subject.case_id().into(),
        logical_key: lineage_logical_key(&subject, predicate, index).unwrap(),
        subject,
        predicate: predicate.into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: inputs,
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "frozen-report-inputs-v1".into(),
        parser_id: "structured-summary".into(),
        parser_version: "1".into(),
        policy_version: "report-scope-v1".into(),
        payload,
    })
    .unwrap()
}

fn materials(context: &ReportReadContext<'_>, id: &str) -> Materials {
    let document = read_report_document_for_case(context).unwrap();
    let selected =
        super::super::selection::resolve(context, &document.sources[0].data_source_id).unwrap();
    let receipt = ReceiptRef::from_snapshot(&selected.receipt).unwrap();
    let generation = receipt.generation().clone();
    let analysis = EvidenceLineageRepo::new(&context.connection)
        .analysis_output_assertion(&selected.receipt)
        .unwrap()
        .unwrap();
    let subject = EvidenceRef::report(generation.clone(), id).unwrap();
    let handle = persistence_source::runtime::open_source_generation_read_only(
        context.case_root,
        &selected.reference.source_id,
        &selected.processing.manifest.generation,
    )
    .unwrap();
    let records = handle
        .artifact_list_by_source_bounded(
            &handle.snapshot(),
            &selected.reference.source_id,
            None,
            128,
            4 * 1024 * 1024,
        )
        .unwrap()
        .records;
    let mut pages = Vec::<AssertionSemanticVersion>::new();
    for (index, records) in records.chunks(2).enumerate() {
        let mut inputs = vec![analysis.clone()];
        let mut files = std::collections::BTreeSet::new();
        let mut witnesses = Vec::new();
        for record in records {
            inputs.push(
                EvidenceRef::artifact(generation.clone(), domain::ArtifactId(record.id.clone()))
                    .unwrap(),
            );
            if let Some(file) = &record.source_object_id {
                files.insert(file.clone());
            }
            witnesses.push(ReportArtifactWitness {
                artifact_id: record.id.clone(),
                source_object_id: record.source_object_id.clone(),
                record_sha256: infrastructure::hashing::sha256_bytes(
                    &serde_json::to_vec(record).unwrap(),
                ),
            });
        }
        inputs.extend(
            files.into_iter().map(|file| {
                EvidenceRef::file(generation.clone(), domain::FileEntryId(file)).unwrap()
            }),
        );
        if let Some(previous) = pages.last() {
            inputs.push(EvidenceRef::assertion(previous.identity().clone()).unwrap());
        }
        pages.push(assertion(
            subject.clone(),
            "report-input-page",
            index as u64,
            inputs,
            serde_json::json!({"records":witnesses,
                "analysisGeneration":selected.processing.manifest.generation,
                "analysisOutputSha256":selected.reference.output_sha256}),
        ));
    }
    let last = pages.last().unwrap().identity().clone();
    let group = assertion(
        subject.clone(),
        "report-source-inputs",
        0,
        vec![
            EvidenceRef::source_revision(generation.source_revision().clone()).unwrap(),
            analysis.clone(),
            EvidenceRef::assertion(last.clone()).unwrap(),
        ],
        serde_json::json!({"inputPages":pages.len(),"inputRecords":records.len(),
        "analysisResult":selected.reference,"analysisGeneration":selected.processing.manifest.generation}),
    );
    let root = assertion(
        subject,
        "report-document",
        0,
        vec![EvidenceRef::assertion(group.identity().clone()).unwrap()],
        serde_json::json!({"fileSha256":"a".repeat(64),"fileSize":10,
            "documentSha256":"b".repeat(64),"scope":context.request.scope,
            "format":context.request.format,"inputPages":pages.len(),"inputRecords":records.len(),
            "inputSources":1,"examiner":document.examiner,"generatedAt":document.generated_at}),
    );
    Materials {
        binding: ReportSourceBinding {
            archive: None,
            generation,
            receipt,
            source_id: selected.reference.source_id,
            output_sha256: selected.reference.output_sha256,
            manifest_sha256: selected.reference.manifest_sha256,
            generation_name: selected.reference.generation_name,
            artifact_generation: selected.processing.manifest.generation,
            object: None,
            analysis: analysis.assertion_identity().unwrap().clone(),
            last_page: Some(last),
            pages: pages.len() as u64,
            records: records.len() as u64,
        },
        pages,
        group,
        root,
    }
}

fn counts(connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized)) -> [u64; 7] {
    fixtures::report_publication_counts(connection).unwrap()
}

#[test]
fn report_owner_rejects_changed_pages_predecessors_totals_and_incomplete_publication() {
    let (_root, active) = imported_case();
    let mut connection = active.write_session().unwrap();
    let selected = request(&active.meta, ReportFormatDto::Json);
    let reader = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
    let context = ReportReadContext {
        connection: reader.read(),
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    };
    for corruption in [
        "missing-artifact",
        "missing-file",
        "duplicate-witness",
        "foreign-file",
        "skip-page",
        "wrong-predecessor",
        "record-total",
        "missing-last-page",
        "repeated-root",
        "unfinished",
        "unknown-write",
        "wrong-source-count",
        "wrong-format",
        "wrong-document-digest",
        "wrong-final-group",
    ] {
        let id = uuid::Uuid::new_v4().to_string();
        super::lineage::register_report(&*connection, &selected, &id);
        let mut materials = materials(&context, &id);
        if corruption == "record-total" {
            materials.binding.records += 1;
        }
        let before = counts(&*connection);
        let rollback: Result<(), persistence_sqlite::repositories::LineageRepoError> = connection
            .with_immediate_tx(|tx| {
                let mut owner =
                    ReportPublication::begin(tx, &active.meta.id.0, &id, vec![materials.binding])
                        .unwrap();
                let result = if matches!(
                    corruption,
                    "missing-artifact" | "missing-file" | "duplicate-witness" | "foreign-file"
                ) {
                    let mut definition = materials.pages[0].definition().clone();
                    match corruption {
                        "missing-artifact" => {
                            definition.fixed_inputs.retain(|input| {
                                input.kind() != domain::evidence_lineage::EvidenceKind::Artifact
                            });
                        }
                        "missing-file" => {
                            definition.fixed_inputs.retain(|input| {
                                input.kind() != domain::evidence_lineage::EvidenceKind::File
                            });
                        }
                        "duplicate-witness" => {
                            let witness = definition.payload["records"][0].clone();
                            definition.payload["records"]
                                .as_array_mut()
                                .unwrap()
                                .push(witness);
                        }
                        "foreign-file" => {
                            definition.fixed_inputs.push(
                                EvidenceRef::file(
                                    GenerationRef::new(
                                        selected_source(&materials.pages[0]),
                                        "unadmitted",
                                    )
                                    .unwrap(),
                                    domain::FileEntryId("foreign-file".into()),
                                )
                                .unwrap(),
                            );
                        }
                        _ => unreachable!(),
                    }
                    owner
                        .publish_page(&AssertionSemanticVersion::new(definition).unwrap())
                        .map(|_| ())
                } else if corruption == "skip-page" {
                    owner.publish_page(&materials.pages[1]).map(|_| ())
                } else if corruption == "wrong-predecessor" {
                    let owner = owner.publish_page(&materials.pages[0]).unwrap();
                    let mut definition = materials.pages[1].definition().clone();
                    let predecessor = materials.pages[0].identity();
                    definition
                        .fixed_inputs
                        .retain(|input| input.assertion_identity() != Some(predecessor));
                    owner
                        .publish_page(&AssertionSemanticVersion::new(definition).unwrap())
                        .map(|_| ())
                } else if corruption == "unfinished" {
                    owner
                        .publish_page(&materials.pages[0])
                        .unwrap()
                        .finish()
                        .map(|_| ())
                } else if corruption == "unknown-write" {
                    persistence_sqlite::repositories::ReportRepo::new(tx)
                        .update_status(&id, "running", Some(90))
                        .unwrap();
                    owner.publish_page(&materials.pages[0]).map(|_| ())
                } else {
                    for page in &materials.pages {
                        if corruption == "missing-last-page"
                            && page.identity() == materials.pages.last().unwrap().identity()
                        {
                            break;
                        }
                        owner = owner.publish_page(page).unwrap();
                    }
                    match owner.publish_source(&materials.group) {
                        Err(error) => Err(error),
                        Ok(owner) => {
                            if matches!(
                                corruption,
                                "wrong-source-count"
                                    | "wrong-format"
                                    | "wrong-document-digest"
                                    | "wrong-final-group"
                            ) {
                                let mut definition = materials.root.definition().clone();
                                match corruption {
                                    "wrong-source-count" => {
                                        definition.payload["inputSources"] = 2.into()
                                    }
                                    "wrong-format" => definition.payload["format"] = "html".into(),
                                    "wrong-document-digest" => {
                                        definition.payload["documentSha256"] = "changed".into()
                                    }
                                    "wrong-final-group" => {
                                        definition.fixed_inputs = vec![EvidenceRef::assertion(
                                            materials.pages.last().unwrap().identity().clone(),
                                        )
                                        .unwrap()]
                                    }
                                    _ => unreachable!(),
                                }
                                assert!(
                                    owner
                                        .publish_document(
                                            &AssertionSemanticVersion::new(definition).unwrap(),
                                        )
                                        .is_err(),
                                    "{corruption}"
                                );
                                return Err(
                                    persistence_sqlite::repositories::LineageRepoError::Binding(
                                        "deliberate rollback",
                                    ),
                                );
                            }
                            let owner = owner.publish_document(&materials.root).unwrap();
                            owner.publish_document(&materials.root).map(|_| ())
                        }
                    }
                };
                assert!(result.is_err(), "{corruption}");
                Err(persistence_sqlite::repositories::LineageRepoError::Binding(
                    "deliberate rollback",
                ))
            });
        assert!(rollback.is_err());
        assert_eq!(counts(&*connection), before, "{corruption}");
    }
}

#[test]
fn empty_case_report_completes_without_source_roots() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/report-fixtures");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "empty-report", None).unwrap();
    let mut connection = active.write_session().unwrap();
    let selected = request(&active.meta, ReportFormatDto::Json);
    let exported = export_report_for_case(ReportExportContext {
        connection: &mut connection,
        case: &active.meta,
        case_root: &active.case_root,
        request: &selected,
        cancel: &AtomicBool::new(false),
    })
    .unwrap();
    assert_eq!(exported.status, ReportStatusDto::Completed);
    assert!(super::lineage::report_facts(&*connection, &exported.id).is_empty());
    assert!(
        persistence_sqlite::repositories::LedgerRepo::new(&*connection)
            .verify(Some(&active.meta.id.0))
            .unwrap()
            .valid
    );
}

fn selected_source(page: &AssertionSemanticVersion) -> domain::structure::SourceRevisionRef {
    page.definition().subject.source().unwrap().clone()
}
