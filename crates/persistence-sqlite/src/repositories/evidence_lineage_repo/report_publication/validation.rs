use std::collections::BTreeSet;

use domain::{
    evidence_lineage::{
        AssertionIdentity, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
    },
    report::{ExportReportRequest, ReportArtifactWitness, REPORT_INPUT_PAGE_ROWS},
};

use super::{LineageRepoError, LineageRepoResult, SourceState};
use crate::repositories::evidence_lineage_repo::storage;

pub(super) struct PageCompletion {
    pub records: u64,
    pub last_artifact: String,
}

pub(super) fn require_identity(
    version: &AssertionSemanticVersion,
    source: &SourceState,
    predicate: &str,
    page: u64,
) -> LineageRepoResult<()> {
    let definition = version.definition();
    let native = source
        .binding
        .object
        .as_ref()
        .map_or(&[][..], |object| object.native_versions.as_slice());
    if version.identity().case_id() != source.subject.case_id()
        || version.identity().logical_key()
            != domain::report::lineage_logical_key(&source.subject, predicate, page)?
        || definition.subject != source.subject
        || definition.predicate != predicate
        || definition.scope != EvidenceScope::subject()
        || definition.confidence != Confidence::Candidate
        || !definition.support_groups.is_empty()
        || definition.assessment_rule != "frozen-report-inputs-v1"
        || definition.parser_id != "structured-summary"
        || definition.parser_version != "1"
        || definition.policy_version != "report-scope-v1"
        || definition.native_versions != native
    {
        return Err(LineageRepoError::Binding("report assertion shape"));
    }
    Ok(())
}

pub(super) fn require_page(
    version: &AssertionSemanticVersion,
    source: &SourceState,
) -> LineageRepoResult<PageCompletion> {
    let binding = &source.binding;
    let payload = version
        .definition()
        .payload
        .as_object()
        .ok_or(LineageRepoError::Binding("report page payload"))?;
    if payload.len() != 3
        || payload
            .get("analysisGeneration")
            .and_then(serde_json::Value::as_str)
            != Some(binding.artifact_generation.as_str())
        || payload
            .get("analysisOutputSha256")
            .and_then(serde_json::Value::as_str)
            != Some(binding.output_sha256.as_str())
        || source.written_pages >= binding.pages
    {
        return Err(LineageRepoError::Binding("report page analysis"));
    }
    let witnesses = payload
        .get("records")
        .and_then(serde_json::Value::as_array)
        .ok_or(LineageRepoError::Binding("report page records"))?;
    if witnesses.is_empty() || witnesses.len() > REPORT_INPUT_PAGE_ROWS {
        return Err(LineageRepoError::Binding("report page rows"));
    }
    let mut expected = common_inputs(source)?;
    if let Some(last) = &source.last_page {
        expected.insert(EvidenceRef::assertion(last.clone())?.canonical_id()?);
    }
    let mut previous = source.last_artifact.clone();
    for witness in witnesses {
        let witness: ReportArtifactWitness = serde_json::from_value(witness.clone())?;
        if let Some(proof) = &binding.archive {
            proof.require_record(&witness)?;
        }
        if previous.as_ref().is_some_and(|prior| {
            (prior.len(), prior.as_bytes())
                >= (witness.artifact_id.len(), witness.artifact_id.as_bytes())
        }) {
            return Err(LineageRepoError::Binding("report artifact order"));
        }
        storage::digest(&witness.record_sha256)?;
        expected.insert(
            EvidenceRef::artifact(
                binding.generation.clone(),
                domain::ArtifactId(witness.artifact_id.clone()),
            )?
            .canonical_id()?,
        );
        if let Some(file) = witness.source_object_id {
            expected.insert(
                EvidenceRef::file(binding.generation.clone(), domain::FileEntryId(file))?
                    .canonical_id()?,
            );
        }
        previous = Some(witness.artifact_id);
    }
    require_inputs(version, &expected)?;
    Ok(PageCompletion {
        records: witnesses.len() as u64,
        last_artifact: previous.ok_or(LineageRepoError::Binding("report page records"))?,
    })
}

pub(super) fn require_group(
    version: &AssertionSemanticVersion,
    source: &SourceState,
    previous_source: Option<&AssertionIdentity>,
) -> LineageRepoResult<()> {
    let binding = &source.binding;
    let expected_payload = serde_json::json!({
        "inputPages":binding.pages, "inputRecords":binding.records,
        "analysisResult":{
            "sourceId":binding.source_id, "receiptId":binding.receipt.id(),
            "outputSha256":binding.output_sha256, "manifestSha256":binding.manifest_sha256,
            "generationName":binding.generation_name,
        },
        "analysisGeneration":binding.artifact_generation,
    });
    if source.written_pages != binding.pages
        || source.written_records != binding.records
        || source.last_page != binding.last_page
        || version.definition().payload != expected_payload
    {
        return Err(LineageRepoError::Binding("report source totals"));
    }
    let mut expected = common_inputs(source)?;
    expected.insert(
        EvidenceRef::source_revision(binding.generation.source_revision().clone())?
            .canonical_id()?,
    );
    for predecessor in source.last_page.iter().chain(previous_source) {
        expected.insert(EvidenceRef::assertion(predecessor.clone())?.canonical_id()?);
    }
    require_inputs(version, &expected)
}

pub(super) fn require_document(
    version: &AssertionSemanticVersion,
    source: &SourceState,
    final_source: Option<&AssertionIdentity>,
    source_count: usize,
    request: &ExportReportRequest,
) -> LineageRepoResult<serde_json::Value> {
    let payload = &version.definition().payload;
    if payload.as_object().map(serde_json::Map::len) != Some(10)
        || payload["inputPages"] != source.binding.pages
        || payload["inputRecords"] != source.binding.records
        || payload["inputSources"] != source_count
        || payload["fileSize"].as_u64().is_none()
        || payload["format"] != serde_json::to_value(request.format)?
        || payload["scope"] != serde_json::to_value(&request.scope)?
        || !(payload["examiner"].is_null() || payload["examiner"].is_string())
    {
        return Err(LineageRepoError::Binding("report document payload"));
    }
    for name in ["fileSha256", "documentSha256"] {
        storage::digest(
            payload[name]
                .as_str()
                .ok_or(LineageRepoError::Binding("report document digest"))?,
        )?;
    }
    let generated = payload["generatedAt"]
        .as_str()
        .ok_or(LineageRepoError::Binding("report document timestamp"))?;
    chrono::DateTime::parse_from_rfc3339(generated)
        .map_err(|_| LineageRepoError::Binding("report document timestamp"))?;
    let mut expected = object_input(source)?;
    let final_source = final_source.ok_or(LineageRepoError::Binding("report final source"))?;
    expected.insert(EvidenceRef::assertion(final_source.clone())?.canonical_id()?);
    require_inputs(version, &expected)?;
    let mut document = payload.clone();
    let fields = document
        .as_object_mut()
        .ok_or(LineageRepoError::Binding("report document payload"))?;
    fields.remove("inputPages");
    fields.remove("inputRecords");
    Ok(document)
}

fn common_inputs(source: &SourceState) -> LineageRepoResult<BTreeSet<String>> {
    let mut expected = object_input(source)?;
    expected.insert(EvidenceRef::assertion(source.binding.analysis.clone())?.canonical_id()?);
    Ok(expected)
}

fn object_input(source: &SourceState) -> LineageRepoResult<BTreeSet<String>> {
    source
        .binding
        .object
        .iter()
        .map(|object| {
            Ok(
                EvidenceRef::object_version(source.subject.case_id(), object.id.clone())?
                    .canonical_id()?,
            )
        })
        .collect()
}

fn require_inputs(
    version: &AssertionSemanticVersion,
    expected: &BTreeSet<String>,
) -> LineageRepoResult<()> {
    let actual = version
        .definition()
        .fixed_inputs
        .iter()
        .map(EvidenceRef::canonical_id)
        .collect::<Result<BTreeSet<_>, _>>()?;
    if actual != *expected {
        return Err(LineageRepoError::Binding("report assertion inputs"));
    }
    Ok(())
}
