use std::collections::BTreeSet;

use crate::CaseWriteTx;
use domain::{
    evidence_lineage::{
        AssertionIdentity, AssertionSemanticVersion, EvidenceRef, GenerationRef,
        LineageRelationKind, ReceiptRef,
    },
    report::ExportReportRequest,
    structure::StorageObjectVersion,
};

use super::{
    projection_validation::PublicationValidation, storage, AssertionPublication,
    EvidenceLineageRepo, HeadExpectation, LineageRepoError, LineageRepoResult,
};

mod archive;
mod binding;
pub use archive::ReportArchiveProof;
mod proof;
mod validation;

pub(super) use proof::ReportInputProof;

pub struct ReportSourceBinding {
    pub archive: Option<ReportArchiveProof>,
    pub generation: GenerationRef,
    pub receipt: ReceiptRef,
    pub source_id: String,
    pub output_sha256: String,
    pub manifest_sha256: String,
    pub generation_name: String,
    pub artifact_generation: String,
    pub object: Option<StorageObjectVersion>,
    pub analysis: AssertionIdentity,
    pub last_page: Option<AssertionIdentity>,
    pub pages: u64,
    pub records: u64,
}

struct SourceState {
    binding: ReportSourceBinding,
    subject: EvidenceRef,
    last_page: Option<AssertionIdentity>,
    written_pages: u64,
    written_records: u64,
    last_artifact: Option<String>,
}

pub struct ReportPublication<'tx, 'connection> {
    tx: &'tx CaseWriteTx<'connection>,
    request: ExportReportRequest,
    sources: Vec<SourceState>,
    phase: Phase,
    previous_source: Option<AssertionIdentity>,
    document: Option<serde_json::Value>,
    roots: Vec<EvidenceRef>,
    changes: u64,
}

enum Phase {
    Pages(usize),
    Groups(usize),
    Documents(usize),
}

impl<'tx, 'connection> ReportPublication<'tx, 'connection> {
    pub fn begin(
        tx: &'tx CaseWriteTx<'connection>,
        case_id: &str,
        report_id: &str,
        bindings: Vec<ReportSourceBinding>,
    ) -> LineageRepoResult<Self> {
        storage::require_case(tx.transaction(), case_id)?;
        let report = crate::repositories::report_repo::ReportRepo::new(tx)
            .find_by_id(case_id, report_id)?
            .filter(|record| record.status == "running")
            .ok_or(LineageRepoError::Binding("running report"))?;
        let request: ExportReportRequest = storage::decode(&report.request_json)?;
        if request.case_id != case_id {
            return Err(LineageRepoError::Binding("report request case"));
        }
        let repository = EvidenceLineageRepo::new(tx);
        let mut subjects = BTreeSet::new();
        let sources = bindings
            .into_iter()
            .map(|binding| {
                binding::validate(&repository, &request, report_id, binding, &mut subjects)
            })
            .collect::<LineageRepoResult<Vec<_>>>()?;
        binding::require_selection(&sources, &request)?;
        let phase = sources
            .iter()
            .position(|source| source.binding.pages > 0)
            .map_or_else(
                || {
                    if sources.is_empty() {
                        Phase::Documents(0)
                    } else {
                        Phase::Groups(0)
                    }
                },
                Phase::Pages,
            );
        let changes = tx.transaction().total_changes();
        Ok(Self {
            tx,
            request,
            sources,
            phase,
            previous_source: None,
            document: None,
            roots: Vec::new(),
            changes,
        })
    }

    pub fn publish_page(mut self, version: &AssertionSemanticVersion) -> LineageRepoResult<Self> {
        self.check_changes()?;
        let Phase::Pages(index) = self.phase else {
            return Err(LineageRepoError::Binding("report page order"));
        };
        let source = &self.sources[index];
        validation::require_identity(version, source, "report-input-page", source.written_pages)?;
        let page = validation::require_page(version, source)?;
        let written_records = source
            .written_records
            .checked_add(page.records)
            .filter(|records| *records <= source.binding.records)
            .ok_or(LineageRepoError::Binding("report record total"))?;
        let internal = source.last_page.as_ref().into_iter().collect::<Vec<_>>();
        self.publish(version, index, &internal)?;
        let source = &mut self.sources[index];
        source.last_page = Some(version.identity().clone());
        source.written_pages += 1;
        source.written_records = written_records;
        source.last_artifact = Some(page.last_artifact);
        if source.written_pages == source.binding.pages {
            self.phase = self.sources[index + 1..]
                .iter()
                .position(|source| source.binding.pages > 0)
                .map_or(Phase::Groups(0), |next| Phase::Pages(index + 1 + next));
        }
        self.changes = self.tx.transaction().total_changes();
        Ok(self)
    }

    pub fn publish_source(mut self, version: &AssertionSemanticVersion) -> LineageRepoResult<Self> {
        self.check_changes()?;
        let Phase::Groups(index) = self.phase else {
            return Err(LineageRepoError::Binding("report source order"));
        };
        let source = &self.sources[index];
        validation::require_identity(version, source, "report-source-inputs", 0)?;
        validation::require_group(version, source, self.previous_source.as_ref())?;
        let internal = source
            .last_page
            .iter()
            .chain(self.previous_source.iter())
            .collect::<Vec<_>>();
        self.publish(version, index, &internal)?;
        self.previous_source = Some(version.identity().clone());
        self.phase = if index + 1 == self.sources.len() {
            Phase::Documents(0)
        } else {
            Phase::Groups(index + 1)
        };
        self.changes = self.tx.transaction().total_changes();
        Ok(self)
    }

    pub fn publish_document(
        mut self,
        version: &AssertionSemanticVersion,
    ) -> LineageRepoResult<Self> {
        self.check_changes()?;
        let Phase::Documents(index) = self.phase else {
            return Err(LineageRepoError::Binding("report document order"));
        };
        let source = self
            .sources
            .get(index)
            .ok_or(LineageRepoError::Binding("report document count"))?;
        validation::require_identity(version, source, "report-document", 0)?;
        let document = validation::require_document(
            version,
            source,
            self.previous_source.as_ref(),
            self.sources.len(),
            &self.request,
        )?;
        if self
            .document
            .as_ref()
            .is_some_and(|prior| *prior != document)
        {
            return Err(LineageRepoError::Binding("report document consistency"));
        }
        let internal = self.previous_source.iter().collect::<Vec<_>>();
        self.publish(version, index, &internal)?;
        self.document = Some(document);
        self.roots
            .push(EvidenceRef::assertion(version.identity().clone())?);
        self.phase = Phase::Documents(index + 1);
        self.changes = self.tx.transaction().total_changes();
        Ok(self)
    }

    pub fn finish(self) -> LineageRepoResult<Vec<EvidenceRef>> {
        self.check_changes()?;
        if !matches!(self.phase, Phase::Documents(index) if index == self.sources.len())
            || self.roots.len() != self.sources.len()
        {
            return Err(LineageRepoError::Binding("incomplete report publication"));
        }
        Ok(self.roots)
    }

    fn publish(
        &self,
        version: &AssertionSemanticVersion,
        index: usize,
        internal: &[&AssertionIdentity],
    ) -> LineageRepoResult<()> {
        let repository = EvidenceLineageRepo::new(self.tx);
        let source = &self.sources[index];
        let proof = ReportInputProof::new(&repository, version, source, internal)?;
        let result = storage::atomic(self.tx.transaction(), || {
            repository.publish_body(
                self.tx.transaction(),
                &AssertionPublication {
                    version,
                    relation: LineageRelationKind::ContentDependency,
                    head: HeadExpectation::Absent,
                    actor_id: "system",
                    projections: &[],
                },
                PublicationValidation::Report(&proof),
                None,
            )
        })?;
        if !result.created {
            return Err(LineageRepoError::Conflict("report assertion"));
        }
        Ok(())
    }

    fn check_changes(&self) -> LineageRepoResult<()> {
        if self.tx.transaction().total_changes() != self.changes {
            return Err(LineageRepoError::Binding("report transaction changed"));
        }
        Ok(())
    }
}
