use std::io::{BufReader, Seek, SeekFrom, Write};

use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
        GenerationRef, ReceiptRef,
    },
    report::{lineage_logical_key, ReportArtifactWitness},
    structure::StorageObjectVersion,
};
use persistence_source::store::ArtifactRecord;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ReportPublication;
use persistence_sqlite::repositories::ReportSourceBinding;
use source_kernel::source_runtime::SourceReadScope;

use super::{selection::SelectedAnalysis, ReportError, ReportReadContext};

pub(super) struct ReportLineage {
    pages: tempfile::NamedTempFile,
    sources: Vec<SourceInputs>,
    pub scopes: Vec<SourceReadScope>,
}

struct SourceInputs {
    archive: Option<persistence_sqlite::repositories::ReportArchiveProof>,
    generation: GenerationRef,
    receipt: ReceiptRef,
    analysis_assertion: EvidenceRef,
    result: persistence_source::analysis_results::AnalysisResultRef,
    artifact_generation: String,
    object: Option<StorageObjectVersion>,
    last: Option<EvidenceRef>,
    pages: u64,
    records: u64,
}

impl ReportLineage {
    pub fn new(directory: &std::path::Path, report_id: &str) -> Result<Self, ReportError> {
        Ok(Self {
            pages: tempfile::Builder::new()
                .prefix(&format!(".report-{report_id}-"))
                .tempfile_in(directory)?,
            sources: Vec::new(),
            scopes: Vec::new(),
        })
    }

    pub fn begin_source(
        &mut self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        scope: SourceReadScope,
        object: Option<StorageObjectVersion>,
        analysis: &SelectedAnalysis,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), ReportError> {
        let analysis_assertion = EvidenceLineageRepo::new(connection)
            .analysis_output_assertion(&analysis.receipt)?
            .ok_or(ReportError::AnalysisUnavailable)?;
        let receipt = ReceiptRef::from_snapshot(&analysis.receipt)?;
        let archive =
            EvidenceLineageRepo::new(connection).report_archive_proof(&receipt, cancel)?;
        self.sources.push(SourceInputs {
            archive,
            generation: GenerationRef::new(scope.source().clone(), scope.generation_identity())?,
            receipt,
            analysis_assertion,
            result: analysis.reference.clone(),
            artifact_generation: analysis.processing.manifest.generation.clone(),
            object,
            last: None,
            pages: 0,
            records: 0,
        });
        self.scopes.push(scope);
        Ok(())
    }

    pub fn page(&mut self, report_id: &str, records: &[ArtifactRecord]) -> Result<(), ReportError> {
        if records.is_empty() {
            return Ok(());
        }
        let source = self
            .sources
            .last_mut()
            .ok_or_else(|| ReportError::Other("report source inputs are missing".into()))?;
        let mut inputs = vec![source.analysis_assertion.clone()];
        let mut witnesses = Vec::new();
        for record in records {
            inputs.push(EvidenceRef::artifact(
                source.generation.clone(),
                domain::ArtifactId(record.id.clone()),
            )?);
            if let Some(file) = &record.source_object_id {
                inputs.push(EvidenceRef::file(
                    source.generation.clone(),
                    domain::FileEntryId(file.clone()),
                )?);
            }
            witnesses.push(ReportArtifactWitness {
                artifact_id: record.id.clone(),
                source_object_id: record.source_object_id.clone(),
                record_sha256: infrastructure::hashing::sha256_bytes(
                    &serde_json::to_vec(record).map_err(std::io::Error::other)?,
                ),
            });
        }
        if let Some(last) = &source.last {
            inputs.push(last.clone());
        }
        let version = version(
            EvidenceRef::report(source.generation.clone(), report_id)?,
            "report-input-page",
            source.pages,
            inputs,
            serde_json::json!({
                "records":witnesses,
                "analysisGeneration":source.artifact_generation,
                "analysisOutputSha256":source.result.output_sha256,
            }),
            source.object.as_ref(),
        )?;
        serde_json::to_writer(self.pages.as_file_mut(), &version).map_err(std::io::Error::other)?;
        self.pages.write_all(b"\n")?;
        source.last = Some(EvidenceRef::assertion(version.identity().clone())?);
        source.pages += 1;
        source.records += records.len() as u64;
        Ok(())
    }

    pub fn publish(
        &mut self,
        tx: &persistence_sqlite::CaseWriteTx<'_>,
        context: &ReportReadContext<'_>,
        report_id: &str,
        size: u64,
        hash: &str,
        document: &domain::report::ReportDocument,
    ) -> Result<Vec<EvidenceRef>, ReportError> {
        let bindings = self
            .sources
            .iter_mut()
            .map(|source| {
                let analysis = source
                    .analysis_assertion
                    .assertion_identity()
                    .cloned()
                    .ok_or(ReportError::AnalysisUnavailable)?;
                Ok(ReportSourceBinding {
                    archive: source.archive.take(),
                    generation: source.generation.clone(),
                    receipt: source.receipt.clone(),
                    source_id: source.result.source_id.clone(),
                    output_sha256: source.result.output_sha256.clone(),
                    manifest_sha256: source.result.manifest_sha256.clone(),
                    generation_name: source.result.generation_name.clone(),
                    artifact_generation: source.artifact_generation.clone(),
                    object: source.object.clone(),
                    analysis,
                    last_page: source
                        .last
                        .as_ref()
                        .map(|reference| {
                            reference
                                .assertion_identity()
                                .cloned()
                                .ok_or(ReportError::AnalysisUnavailable)
                        })
                        .transpose()?,
                    pages: source.pages,
                    records: source.records,
                })
            })
            .collect::<Result<Vec<_>, ReportError>>()?;
        let mut publication =
            ReportPublication::begin(tx, &context.case.id.0, report_id, bindings)?;
        self.pages.as_file_mut().seek(SeekFrom::Start(0))?;
        let stream =
            serde_json::Deserializer::from_reader(BufReader::new(self.pages.as_file_mut()))
                .into_iter::<AssertionSemanticVersion>();
        for page in stream {
            super::ensure_active(context.cancel)?;
            publication = publication.publish_page(&page.map_err(std::io::Error::other)?)?;
        }
        let document_hash = infrastructure::hashing::sha256_bytes(
            &serde_json::to_vec(document).map_err(std::io::Error::other)?,
        );
        let mut combined = None;
        for source in &self.sources {
            let mut inputs = vec![EvidenceRef::source_revision(
                source.generation.source_revision().clone(),
            )?];
            inputs.push(source.analysis_assertion.clone());
            inputs.extend(source.last.iter().cloned());
            inputs.extend(combined.iter().cloned());
            let group = version(
                EvidenceRef::report(source.generation.clone(), report_id)?,
                "report-source-inputs",
                0,
                inputs,
                serde_json::json!({
                    "inputPages":source.pages,
                    "inputRecords":source.records,
                    "analysisResult":source.result,
                    "analysisGeneration":source.artifact_generation,
                }),
                source.object.as_ref(),
            )?;
            publication = publication.publish_source(&group)?;
            combined = Some(EvidenceRef::assertion(group.identity().clone())?);
        }
        for source in &self.sources {
            let root = version(
                EvidenceRef::report(source.generation.clone(), report_id)?,
                "report-document",
                0,
                combined.iter().cloned().collect(),
                serde_json::json!({
                    "fileSha256":hash, "fileSize":size, "documentSha256":document_hash,
                    "scope":document.scope, "format":context.request.format,
                    "inputPages":source.pages, "inputRecords":source.records,
                    "inputSources":self.sources.len(),
                    "examiner":document.examiner, "generatedAt":document.generated_at,
                }),
                source.object.as_ref(),
            )?;
            publication = publication.publish_document(&root)?;
        }
        Ok(publication.finish()?)
    }
}

fn version(
    subject: EvidenceRef,
    predicate: &str,
    page: u64,
    mut inputs: Vec<EvidenceRef>,
    payload: serde_json::Value,
    object: Option<&StorageObjectVersion>,
) -> Result<AssertionSemanticVersion, ReportError> {
    if let Some(object) = object {
        inputs.push(EvidenceRef::object_version(
            subject.case_id(),
            object.id.clone(),
        )?);
    }
    let inputs = inputs
        .into_iter()
        .map(|input| Ok((input.canonical_id()?, input)))
        .collect::<Result<std::collections::BTreeMap<_, _>, ReportError>>()?
        .into_values()
        .collect();
    Ok(AssertionSemanticVersion::new(AssertionDefinition {
        case_id: subject.case_id().into(),
        logical_key: lineage_logical_key(&subject, predicate, page)?,
        subject,
        predicate: predicate.into(),
        scope: EvidenceScope::subject(),
        native_versions: object.map_or_else(Vec::new, |object| object.native_versions.clone()),
        fixed_inputs: inputs,
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "frozen-report-inputs-v1".into(),
        parser_id: "structured-summary".into(),
        parser_version: "1".into(),
        policy_version: "report-scope-v1".into(),
        payload,
    })?)
}
