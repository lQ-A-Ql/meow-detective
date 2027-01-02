//! Case-side registration and read capability for sealed native records.
mod cache;
mod merge;
mod preparation;
mod prepared_lookup;
mod read;
mod reference_filter;
mod register;
mod register_support;
mod required_inputs;
pub(super) use cache::{ProjectionArchives, RegistrationCache};
pub(super) use merge::Lookup;
pub use preparation::ArchiveRegistrationPreparation;
pub use reference_filter::HistoricalReferenceKeys;
pub(super) use required_inputs::ResolvedOutputs;

use domain::evidence_lineage::{
    AssertionIdentity, AssertionSemanticVersion, EvidenceRef, ExecutionEvidenceLink,
    LineageRelationKind,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::OnceLock};

use super::{support, EvidenceSupportLink, LineageRepoError, LineageRepoResult, SealedLineageFact};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchiveSeal {
    pub manifest: String,
    pub storage_key: String,
    pub root: String,
    pub index_digest: String,
    pub receipt_id: String,
    pub count: u64,
    pub source_id: String,
    pub revision: u64,
    pub kind: String,
    pub prior_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub intent: String,
    pub sequence: u64,
    pub seal: ArchiveSeal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeRecord {
    pub version: AssertionSemanticVersion,
    pub relation: LineageRelationKind,
    pub execution: ExecutionEvidenceLink,
    pub page: String,
    pub position: u32,
    pub previous: Option<AssertionIdentity>,
    pub first_publication: bool,
}

impl NativeRecord {
    pub fn links(&self) -> LineageRepoResult<Vec<EvidenceSupportLink>> {
        Ok(
            support::prepare_support_entries(&self.version, self.relation)?
                .1
                .into_iter()
                .map(|entry| entry.link)
                .collect(),
        )
    }

    pub fn references(&self) -> impl Iterator<Item = &EvidenceRef> {
        let definition = self.version.definition();
        std::iter::once(&definition.subject)
            .chain(&definition.fixed_inputs)
            .chain(std::iter::once(self.execution.subject()))
    }

    pub fn head_changed(&self) -> bool {
        self.previous.as_ref() != Some(self.version.identity())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Index {
    Version,
    Head,
    Reference,
    Execution,
    ByAssertion,
    ByInput,
    BySubject,
    AnalysisObject,
}

pub struct IndexedRecord {
    pub ordinal: u64,
    pub record: NativeRecord,
}

/// Compact historical File reference avoiding JSON round-trips and re-hashing on lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalFileReference {
    pub generation: domain::evidence_lineage::GenerationRef,
    pub file_entry_id: domain::FileEntryId,
}

impl HistoricalFileReference {
    pub fn matches(&self, reference: &EvidenceRef) -> bool {
        reference.kind() == domain::evidence_lineage::EvidenceKind::File
            && reference.generation() == Some(&self.generation)
            && reference.local_id() == Some(self.file_entry_id.0.as_str())
    }

    pub fn into_evidence_ref(self) -> LineageRepoResult<EvidenceRef> {
        Ok(EvidenceRef::file(self.generation, self.file_entry_id)?)
    }
}

pub type HistoricalReferenceLookup =
    dyn FnMut(
        &[String],
    ) -> LineageRepoResult<std::collections::HashMap<String, HistoricalFileReference>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalAssertion {
    pub identity: AssertionIdentity,
    pub content_sha256: String,
    pub relation: LineageRelationKind,
}

pub trait HistoricalAssertionLookup {
    fn require_current(&self) -> LineageRepoResult<()>;

    fn lookup_many(
        &self,
        index: Index,
        ids: &[&str],
    ) -> LineageRepoResult<std::collections::HashMap<String, HistoricalAssertion>>;

    fn lookup(&self, index: Index, id: &str) -> LineageRepoResult<Option<HistoricalAssertion>> {
        Ok(self.lookup_many(index, &[id])?.remove(id))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedOutputAssertion {
    pub assertion: EvidenceRef,
    pub subject: EvidenceRef,
    pub fixed_inputs: Vec<EvidenceRef>,
    pub relation: LineageRelationKind,
    pub ledger_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArchivedSubjectInspect {
    pub matched_reference: Option<EvidenceRef>,
    pub outputs: Vec<ArchivedOutputAssertion>,
}

pub trait PreparedArchiveLookup {
    fn require_verified_epoch(&self) -> LineageRepoResult<()>;
    fn lookup_version(&self, id: &str) -> LineageRepoResult<Option<(u64, NativeRecord)>>;
    fn prepare_reference_lookup(
        &self,
        scope: &domain::structure::SourceRevisionRef,
        registrations: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<(
        std::rc::Rc<HistoricalReferenceKeys>,
        Box<HistoricalReferenceLookup>,
    )>;
    fn inspect_subject(
        &self,
        case: &str,
        source: &domain::structure::SourceRevisionRef,
        id: &str,
    ) -> LineageRepoResult<ArchivedSubjectInspect> {
        self.inspect_subjects(case, source, &[id.to_owned()])?
            .remove(id)
            .ok_or(LineageRepoError::Conflict(
                "incomplete archive subject lookup",
            ))
    }
    fn inspect_subjects(
        &self,
        case: &str,
        source: &domain::structure::SourceRevisionRef,
        ids: &[String],
    ) -> LineageRepoResult<std::collections::HashMap<String, ArchivedSubjectInspect>>;
    fn scan(
        &self,
        registration: &Registration,
        index: Index,
        key: &str,
        after: Option<u64>,
        limit: usize,
        reverse: bool,
    ) -> LineageRepoResult<Option<Vec<IndexedRecord>>>;
}

pub trait ArchiveRead: std::any::Any {
    fn advance_lookup(
        &self,
        registrations: &std::rc::Rc<Vec<Registration>>,
        cancel: &std::sync::atomic::AtomicBool,
        until: std::time::Instant,
    ) -> LineageRepoResult<bool>;

    fn prepare_lookup(
        &self,
        registrations: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<std::rc::Rc<dyn PreparedArchiveLookup>>;

    fn prepare_assertion_history(
        &self,
        registrations: Vec<Registration>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<Box<dyn HistoricalAssertionLookup>>;

    fn latest_head(
        &self,
        registration: &Registration,
        key: &str,
        changes_only: bool,
    ) -> LineageRepoResult<Option<IndexedRecord>>;

    fn scan(
        &self,
        registration: &Registration,
        index: Index,
        key: &str,
        after: u64,
        limit: usize,
    ) -> LineageRepoResult<Vec<IndexedRecord>>;

    fn verify(&self, registration: &Registration) -> LineageRepoResult<()>;
    fn start_verification(
        &self,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<Box<dyn ArchiveRecordVerification>>;

    fn verify_records(
        &self,
        registration: &Registration,
        visit: &mut dyn FnMut(&NativeRecord) -> LineageRepoResult<()>,
    ) -> LineageRepoResult<()>;
}

pub trait ArchiveRecordVerification {
    fn advance(
        &mut self,
        cancel: &std::sync::atomic::AtomicBool,
        until: Option<std::time::Instant>,
        published_parents: &mut dyn FnMut(&[&EvidenceRef]) -> LineageRepoResult<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> LineageRepoResult<Option<VerifiedArchive>>;
}

pub trait ArchiveCommitProof {
    fn hold_for_commit(&self) -> LineageRepoResult<std::sync::RwLockReadGuard<'_, u64>>;
}

pub struct VerifiedArchive {
    pub proof: Box<dyn ArchiveCommitProof>,
    pub processing: Option<Box<dyn VerifiedArchiveRecords>>,
}

pub type ArchiveSubjectLookup<'a> = dyn FnMut(
        &[&EvidenceRef],
    ) -> LineageRepoResult<std::collections::HashMap<String, ArchivedSubjectInspect>>
    + 'a;

/// Inputs needed for current-case validation, extracted during archive preflight.
pub struct ArchiveRegistrationInput<'a> {
    pub execution_subject: &'a EvidenceRef,
    pub subject: &'a EvidenceRef,
    pub fixed_inputs: &'a [EvidenceRef],
    pub historical_parents: &'a [bool],
    pub historical_outputs: Option<&'a [ArchivedOutputAssertion]>,
}

/// Replays only the validation inputs extracted from the verified archive.
pub trait VerifiedArchiveRecords {
    fn execution(&self) -> Option<&ExecutionEvidenceLink>;

    fn visit_batches(
        &self,
        visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> LineageRepoResult<()>,
    ) -> LineageRepoResult<()>;
}

pub struct PreparedArchiveRegistration {
    case_root: std::path::PathBuf,
    seal: ArchiveSeal,
    proof: Box<dyn ArchiveCommitProof>,
    validation: Option<(
        Box<dyn VerifiedArchiveRecords>,
        reference_filter::RegistrationReferenceFilter,
    )>,
    lookup: Option<PreparedArchiveHistory>,
}

impl PreparedArchiveRegistration {
    pub fn hold_for_commit(&self) -> LineageRepoResult<std::sync::RwLockReadGuard<'_, u64>> {
        self.proof.hold_for_commit()
    }

    pub fn refresh_lookup(
        &mut self,
        session: &mut super::ProjectionSession,
        connection: &crate::CaseWriteSession,
        cancel: &std::sync::atomic::AtomicBool,
        until: std::time::Instant,
    ) -> LineageRepoResult<bool> {
        let (records, filter) = self
            .validation
            .as_ref()
            .ok_or(LineageRepoError::Binding("archive reference filter"))?;
        let execution = records
            .execution()
            .ok_or(LineageRepoError::Binding("archive execution"))?;
        let case = execution.subject().case_id();
        let repo = super::EvidenceLineageRepo::new(connection);
        if !session.advance_archive_lookup(connection, cancel, until)? {
            return Ok(false);
        }
        let registrations = session.archive_registrations(connection)?;
        let reader = session.archive_reader_for(connection)?;
        filter.require_current(&repo, case, &self.seal)?;
        let history = self
            .lookup
            .as_mut()
            .ok_or(LineageRepoError::Binding("archive lookup preparation"))?;
        history.lookup.require_verified_epoch()?;
        if !registrations.starts_with(&history.registrations) {
            return Err(LineageRepoError::ArchiveHistoryChanged);
        }
        history.lookup = reader.prepare_lookup(&registrations, cancel)?;
        history.registrations = registrations;
        Ok(true)
    }
}

struct PreparedArchiveHistory {
    registrations: std::rc::Rc<Vec<Registration>>,
    lookup: std::rc::Rc<dyn PreparedArchiveLookup>,
}

impl PreparedArchiveHistory {
    fn require_current<M: crate::CaseAccessMode>(
        &self,
        repo: &super::EvidenceLineageRepo<'_, M>,
        case: &str,
    ) -> LineageRepoResult<()> {
        self.lookup.require_verified_epoch()?;
        if *self.registrations != repo.archives(case, i64::MAX as u64)? {
            return Err(super::LineageRepoError::ArchiveHistoryChanged);
        }
        Ok(())
    }
}

type ReaderFactory = fn(&Path) -> LineageRepoResult<Box<dyn ArchiveRead>>;
static READER: OnceLock<ReaderFactory> = OnceLock::new();

pub fn install_reader(open: ReaderFactory) {
    READER.get_or_init(|| open);
}

pub(super) fn open_reader(conn: &rusqlite::Connection) -> LineageRepoResult<Box<dyn ArchiveRead>> {
    let root = crate::connection::case_root_from_connection(conn)?
        .ok_or(LineageRepoError::Binding("archive case root"))?;
    READER
        .get()
        .ok_or(LineageRepoError::NotFound("archive reader"))?(&root)
}

impl<M: crate::CaseAccessMode> super::EvidenceLineageRepo<'_, M> {
    pub fn validate_archive_record(
        &self,
        fact: &SealedLineageFact,
        execution: &ExecutionEvidenceLink,
        evidence: &super::SnapshotExecutionEvidence,
        object_version: Option<&domain::structure::StorageObjectVersion>,
    ) -> LineageRepoResult<()> {
        let definition = fact.version.definition();
        use domain::evidence_lineage::EvidenceKind;
        let generation = execution.verification().receipt().generation();
        let object_version = (definition.subject.kind() == EvidenceKind::Artifact)
            .then_some(object_version)
            .flatten();
        if !definition.support_groups.is_empty()
            || definition.subject.generation() != Some(generation)
            || definition.fixed_inputs.is_empty()
            || definition.fixed_inputs.iter().any(|input| {
                if let Some(id) = input.object_version_id() {
                    input.case_id() != generation.case_id()
                        || object_version.is_none_or(|version| &version.id != id)
                } else {
                    input.source() != Some(generation.source_revision())
                        || input.generation().is_some_and(|g| g != generation)
                }
            })
            || execution.subject().assertion_identity() != Some(fact.version.identity())
            || execution.verification().scope() != &definition.scope
            || definition.policy_version != evidence.receipt.policy_version
            || definition.parser_id != evidence.receipt.verifier_id
            || execution.verification().receipt().id() != evidence.receipt.id
        {
            return Err(LineageRepoError::Binding("archive record scope"));
        }
        validate_archive_object_version(definition, object_version)?;
        validate_archive_fact_shape(definition, fact.relation, evidence)?;
        self.require_snapshot_member(
            execution,
            &definition.subject,
            evidence,
            Some(&fact.version),
        )
    }
}

fn validate_archive_object_version(
    definition: &domain::evidence_lineage::AssertionDefinition,
    object_version: Option<&domain::structure::StorageObjectVersion>,
) -> LineageRepoResult<()> {
    let inputs = &definition.fixed_inputs;
    let mapping_matches = match object_version {
        Some(version) => {
            inputs
                .iter()
                .filter(|input| input.object_version_id().is_some())
                .count()
                == 1
                && definition.native_versions.len() == version.native_versions.len()
                && version
                    .native_versions
                    .iter()
                    .all(|native| definition.native_versions.contains(native))
        }
        None => definition.native_versions.is_empty(),
    };
    if !mapping_matches {
        return Err(LineageRepoError::Binding("archive object version"));
    }
    Ok(())
}

fn validate_archive_fact_shape(
    definition: &domain::evidence_lineage::AssertionDefinition,
    relation: LineageRelationKind,
    evidence: &super::SnapshotExecutionEvidence,
) -> LineageRepoResult<()> {
    use domain::evidence_lineage::EvidenceKind;
    let inputs = &definition.fixed_inputs;
    let valid = match (
        definition.subject.kind(),
        definition.predicate.as_str(),
        relation,
    ) {
        (EvidenceKind::File, "native-namespace-record", LineageRelationKind::Observation) => {
            inputs.len() == 1 && inputs[0].kind() == EvidenceKind::SourceRevision
        }
        (
            EvidenceKind::Artifact,
            "native-parser-record",
            LineageRelationKind::ContentDependency,
        ) => {
            inputs
                .iter()
                .filter(|i| i.kind() == EvidenceKind::SourceRevision)
                .count()
                == 1
                && inputs.iter().all(|i| {
                    matches!(
                        i.kind(),
                        EvidenceKind::SourceRevision
                            | EvidenceKind::File
                            | EvidenceKind::ObjectVersion
                    )
                })
                && inputs
                    .iter()
                    .filter(|i| i.kind() == EvidenceKind::File)
                    .count()
                    <= 1
        }
        (
            EvidenceKind::Timeline,
            "native-timeline-record",
            LineageRelationKind::ContentDependency,
        ) => inputs.len() == 1 && evidence.analysis_profile.as_deref() == Some("native-processing"),
        _ => false,
    };
    if !valid {
        return Err(LineageRepoError::Binding("archive fact type"));
    }
    Ok(())
}
