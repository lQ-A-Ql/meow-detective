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
mod session;
mod validate;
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

use super::{support, EvidenceSupportLink, LineageRepoError, LineageRepoResult};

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
    fn take_missing_slots(&self) -> Vec<Registration> {
        Vec::new()
    }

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

    fn advance_scoped_lookup(
        &self,
        registrations: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
        until: std::time::Instant,
    ) -> LineageRepoResult<bool>;

    fn prepare_lookup(
        &self,
        registrations: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<std::rc::Rc<dyn PreparedArchiveLookup>>;

    fn prepare_scoped_lookup(
        &self,
        case_registrations: &[Registration],
        verified_scope: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<std::rc::Rc<dyn PreparedArchiveLookup>>;

    fn start_processing_verification(
        &self,
        seal: &ArchiveSeal,
        case: &str,
        history: &std::rc::Rc<dyn PreparedArchiveLookup>,
        source_registrations: &[Registration],
    ) -> LineageRepoResult<Box<dyn ArchiveRecordVerification>>;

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

    fn take_missing_slots(&self) -> Vec<Registration> {
        Vec::new()
    }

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

/// Pure compute runner supplied by callers (e.g. backed by `ComputeLanes`).
/// Must never touch SQLite connections, `!Send` state, or Meta epoch guards.
pub trait ArchiveWorkRunner {
    fn is_parallel(&self) -> bool {
        false
    }

    fn run_indexed(
        &self,
        count: usize,
        cancel: &std::sync::atomic::AtomicBool,
        work: &(dyn Fn(usize) + Sync),
    );
}

pub struct SerialArchiveWorkRunner;

impl ArchiveWorkRunner for SerialArchiveWorkRunner {
    fn run_indexed(
        &self,
        count: usize,
        cancel: &std::sync::atomic::AtomicBool,
        work: &(dyn Fn(usize) + Sync),
    ) {
        for idx in 0..count {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            work(idx);
        }
    }
}

pub trait ArchiveRecordVerification {
    fn advance(
        &mut self,
        cancel: &std::sync::atomic::AtomicBool,
        until: Option<std::time::Instant>,
        published_parents: &mut dyn FnMut(&[&EvidenceRef]) -> LineageRepoResult<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> LineageRepoResult<Option<VerifiedArchive>>;

    fn advance_with_runner(
        &mut self,
        cancel: &std::sync::atomic::AtomicBool,
        until: Option<std::time::Instant>,
        published_parents: &mut dyn FnMut(&[&EvidenceRef]) -> LineageRepoResult<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
        _runner: &dyn ArchiveWorkRunner,
    ) -> LineageRepoResult<Option<VerifiedArchive>> {
        self.advance(cancel, until, published_parents, subjects)
    }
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
        filter.require_current(&repo, case, &self.seal)?;
        let registrations = session.archive_registrations(connection)?;
        let reader = session.archive_reader_for(connection)?;
        let history = self
            .lookup
            .as_mut()
            .ok_or(LineageRepoError::Binding("archive lookup preparation"))?;
        if !registrations.starts_with(&history.registrations) {
            return Err(LineageRepoError::ArchiveHistoryChanged);
        }
        let missing = history.lookup.take_missing_slots();
        if !missing.is_empty() {
            if !reader.advance_scoped_lookup(&missing, cancel, until)? {
                return Ok(false);
            }
            history.lookup = reader.prepare_scoped_lookup(&registrations, &missing, cancel)?;
            history.registrations = registrations;
            return Ok(true);
        }
        history.lookup = reader.prepare_scoped_lookup(&registrations, &[], cancel)?;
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
