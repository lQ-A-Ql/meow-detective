use super::super::{
    audit, reference_validation, storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult,
    ProjectionExecutionAuthority,
};
use super::{
    reference_filter::RegistrationReferenceFilter, ArchiveSeal, PreparedArchiveRegistration,
    Registration,
};
use crate::repositories::AuditAction;
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use rusqlite::params;
use std::collections::{HashMap, HashSet, VecDeque};

const PARENT_MEMO_ENTRIES: usize = 4096;
const SUBJECT_MEMO_ENTRIES: usize = 256;
const MAX_MEMO_TEXT_BYTES: usize = 512;

struct RegistrationLookup<T> {
    entries: HashMap<String, (EvidenceRef, T)>,
    order: VecDeque<String>,
    limit: usize,
}

impl<T: Copy> RegistrationLookup<T> {
    fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            limit,
        }
    }

    fn get(
        &mut self,
        reference: &EvidenceRef,
        read: impl FnOnce(&str) -> LineageRepoResult<T>,
    ) -> LineageRepoResult<T> {
        let id = reference.canonical_id()?;
        if let Some((saved, answer)) = self.entries.get(&id) {
            if saved == reference {
                return Ok(*answer);
            }
            // Keep the same exact lookup and comparison for an ID/body conflict.
            return read(&id);
        }
        let answer = read(&id)?;
        if self.limit > 0
            && reference
                .generation()
                .zip(reference.local_id())
                .is_some_and(|(generation, local)| {
                    let source = generation.source_revision();
                    id.len() * 3
                        + source.case_id.len()
                        + source.source_id.len()
                        + generation.generation().len()
                        + local.len()
                        <= MAX_MEMO_TEXT_BYTES
                })
        {
            if self.entries.len() == self.limit {
                let oldest = self.order.pop_front().expect("nonempty registration memo");
                self.entries.remove(&oldest);
            }
            self.order.push_back(id.clone());
            self.entries.insert(id, (reference.clone(), answer));
        }
        Ok(answer)
    }
}

#[derive(Clone, Copy)]
enum FileParent {
    Published,
    Catalog,
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn archive_sequence(
        &self,
        case: &str,
        source: &str,
        revision: u64,
        kind: &str,
    ) -> LineageRepoResult<u64> {
        Ok(self.conn.query_row(
            "SELECT coalesce(max(ledger_sequence),0) FROM lineage_archives
             WHERE case_id=?1 AND source_id=?2 AND source_revision=?3 AND kind=?4",
            params![case, source, revision, kind],
            |row| row.get(0),
        )?)
    }

    pub fn require_prepared_archive_history(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        case: &str,
        prepared: &PreparedArchiveRegistration,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx.transaction())?;
        if let Some((_, filter)) = &prepared.validation {
            filter.require_current(self, case, &prepared.seal)?;
        }
        Ok(())
    }

    pub fn register_archive(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        prepared: &PreparedArchiveRegistration,
        cancel: &std::sync::atomic::AtomicBool,
        catalog_contains: impl Fn(&str) -> LineageRepoResult<bool>,
    ) -> LineageRepoResult<u64>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx.transaction())?;
        let seal = &prepared.seal;
        let claim = authority.claim.clone();
        self.validate_archive_registration_header(tx, authority, prepared, &claim, seal)?;
        if let Some((records, filter)) = &prepared.validation {
            filter.require_current(self, &claim.case_id, seal)?;
            authority
                .validation
                .begin_archive_case(self, &claim.case_id)?;
            let validation = self.validate_archive_registration_records(
                tx,
                authority,
                (records.as_ref(), filter),
                cancel,
                catalog_contains,
            );
            authority.validation.end_archive_case();
            validation?;
        }
        let sequence = audit::append(
            tx.transaction(),
            &claim.case_id,
            "system",
            AuditAction::LineageArchivePublish,
            &claim.intent_id,
            seal,
        )?;
        self.conn.execute(
            "INSERT INTO lineage_archives
             (case_id,intent_id,source_id,source_revision,manifest_sha256,archive_sha256,fact_count,ledger_sequence,kind)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![claim.case_id,claim.intent_id,seal.source_id,seal.revision,
                seal.manifest,seal.root,seal.count,sequence,seal.kind])?;
        authority.archive_registered = true;
        authority.effects.reset = true;
        Ok(sequence)
    }

    fn validate_archive_registration_header(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        authority: &ProjectionExecutionAuthority<'_, '_>,
        prepared: &PreparedArchiveRegistration,
        claim: &super::super::ProjectionClaim,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<()> {
        if crate::connection::case_root_from_connection(self.conn)?.as_ref()
            != Some(&prepared.case_root)
        {
            return Err(LineageRepoError::Binding("archive case root"));
        }
        let source = authority.receipt.source_revision();
        let intent = self
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("archive intent"))?;
        let saved = self
            .version(&claim.case_id, &intent.assertion_version_id)?
            .ok_or(LineageRepoError::NotFound("archive manifest"))?;
        let manifest = &saved.version.definition().payload["manifest"];
        let valid_adapter = match seal.kind.as_str() {
            "namespace" => {
                manifest["origin"]["nativeKind"] == "namespace"
                    && authority.activity.work.operation_id == "traverse-native-namespace"
            }
            "native-processing" => {
                manifest["origin"]["analysisProfile"] == "native-processing"
                    && authority.activity.work.adapter_id == "native-processing"
            }
            _ => false,
        };
        if !valid_adapter
            || seal.manifest != authority.manifest_sha256
            || seal.receipt_id != authority.receipt.id()
            || seal.source_id != source.source_id
            || seal.revision != source.revision
            || seal.count == 0
            || seal.count.checked_add(1) != manifest["factCount"].as_u64()
            || intent.progress.completed_items != 0
            || intent.claim.as_ref() != Some(claim)
            || !std::ptr::eq(tx.transaction(), authority.transaction)
        {
            return Err(LineageRepoError::Binding("archive registration"));
        }
        storage::digest(&seal.root)?;
        storage::digest(&seal.index_digest)?;
        storage::digest(&seal.storage_key)?;
        reference_validation::require_current(self.conn, source)?;
        if self.archive_sequence(&claim.case_id, &seal.source_id, seal.revision, &seal.kind)?
            != seal.prior_sequence
        {
            return Err(LineageRepoError::HeadConflict);
        }
        Ok(())
    }

    fn validate_archive_registration_records(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        inputs: (
            &dyn super::VerifiedArchiveRecords,
            &RegistrationReferenceFilter,
        ),
        cancel: &std::sync::atomic::AtomicBool,
        catalog_contains: impl Fn(&str) -> LineageRepoResult<bool>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        // Sealing runs outside SQLite. Recheck mutable evidence state against the same
        // SQLite write snapshot that makes the sealed archive visible.
        // The visit only reads reference bodies and catalog membership. The
        // receipt/availability checks below are still evaluated separately.
        let mut subjects = RegistrationLookup::new(SUBJECT_MEMO_ENTRIES);
        let mut parents = RegistrationLookup::new(PARENT_MEMO_ENTRIES);
        let (records, filter) = inputs;
        let execution = records
            .execution()
            .ok_or(LineageRepoError::Binding("archive execution binding"))?;
        authority.require_link(tx.transaction(), execution)?;
        let generation = execution.verification().receipt().generation();

        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let mut probe_elapsed = std::time::Duration::ZERO;
        let mut probe_batches = 0;
        let mut probe_subjects = 0;
        let mut probe_hits = 0;
        let result = records.visit_batches(&mut |batch| {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(LineageRepoError::Database(crate::DbError::ReadCancelled));
            }
            let case = &authority.claim.case_id;
            let ids = file_output_candidates(case, generation, batch)?;
            let started = profile.then(std::time::Instant::now);
            let present = required_output_subjects(self.conn, case, &ids)?;
            if let Some(start) = started {
                probe_elapsed += start.elapsed();
                probe_batches += ids.len().div_ceil(OUTPUT_QUERY_SUBJECTS);
                probe_subjects += ids.len();
                probe_hits += present.len();
            }
            for record in batch {
                self.validate_archive_registration_record(
                    authority,
                    record,
                    generation,
                    filter,
                    cancel,
                    &catalog_contains,
                    &mut subjects,
                    &mut parents,
                    &present,
                )?;
            }
            Ok(())
        });
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveFileOutputProbe",
            succeeded = result.is_ok(), probe_batches, probe_subjects, probe_hits,
            probe_ns = probe_elapsed.as_nanos() as u64, "probed file outputs in archive registration");
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_archive_registration_record(
        &self,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        record: &super::ArchiveRegistrationInput<'_>,
        generation: &domain::evidence_lineage::GenerationRef,
        filter: &RegistrationReferenceFilter,
        cancel: &std::sync::atomic::AtomicBool,
        catalog_contains: &impl Fn(&str) -> LineageRepoResult<bool>,
        subjects: &mut RegistrationLookup<bool>,
        parents: &mut RegistrationLookup<FileParent>,
        has_outputs: &HashSet<String>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(LineageRepoError::Database(crate::DbError::ReadCancelled));
        }
        if !matches!(
            record.subject.kind(),
            domain::evidence_lineage::EvidenceKind::Artifact
                | domain::evidence_lineage::EvidenceKind::Timeline
        ) {
            return Err(LineageRepoError::Binding("processing archive evidence"));
        }
        let subject = record.subject;
        authority.validation.require_receipt_inputs(self, subject)?;
        if subjects.get(subject, |id| {
            let Some(previous) = self.bound_reference_with_archive_filter(
                subject,
                id,
                filter.excludes(subject, id),
            )?
            else {
                return Ok(false);
            };
            if &previous != subject {
                return Err(LineageRepoError::Conflict("reference body"));
            }
            Ok(true)
        })? {
            authority.validation.require_available(self, subject)?;
        }
        if record.fixed_inputs.len() != record.historical_parents.len() {
            return Err(LineageRepoError::Conflict("archive parent proofs"));
        }
        for (parent, historical) in record.fixed_inputs.iter().zip(record.historical_parents) {
            let route = if parent.kind() == EvidenceKind::File
                && parent.generation() == Some(generation)
            {
                parents.get(parent, |id| {
                    // The historical answer is bound to the checked archive list.
                    // SQLite bodies may have appeared since preparation.
                    if let Some(current) =
                        self.bound_reference_with_archive_filter(parent, id, true)?
                    {
                        if &current != parent {
                            return Err(LineageRepoError::Conflict("reference body"));
                        }
                        return Ok(FileParent::Published);
                    }
                    if *historical {
                        return Ok(FileParent::Published);
                    }
                    // A matching catalog may prove a file before its
                    // independent namespace projection is published.
                    let file_id = parent
                        .local_id()
                        .ok_or(LineageRepoError::Binding("archive parent file identity"))?;
                    if !catalog_contains(file_id)? {
                        return Err(LineageRepoError::Binding("archive parent file membership"));
                    }
                    Ok(FileParent::Catalog)
                })?
            } else {
                authority.validation.require_available(self, parent)?;
                authority.validation.require_receipt_inputs(self, parent)?;
                continue;
            };
            match route {
                FileParent::Published => authority.validation.require_available_with_bound_root(
                    self,
                    parent,
                    has_outputs.contains(&parent.canonical_id()?),
                )?,
                FileParent::Catalog => authority.validation.require_generation(self, generation)?,
            }
            authority.validation.require_receipt_inputs(self, parent)?;
        }
        Ok(())
    }

    /// Verify the sealed bytes without owning the case writer. Registration
    /// still checks current evidence and lease state inside its transaction.
    pub fn prepare_archive_registration(
        &self,
        case: &str,
        seal: ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<PreparedArchiveRegistration> {
        if !self.conn.is_autocommit() {
            return Err(LineageRepoError::Binding(
                "archive verification requires no case transaction",
            ));
        }
        let reader = if seal.kind == "native-processing" {
            Some(self.reader()?)
        } else {
            None
        };
        self.prepare_archive_registration_using(case, seal, cancel, reader)
    }

    pub(in super::super) fn prepare_archive_registration_using(
        &self,
        case: &str,
        seal: ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
        reader: Option<&dyn super::ArchiveRead>,
    ) -> LineageRepoResult<PreparedArchiveRegistration> {
        let case_root = crate::connection::case_root_from_connection(self.conn)?
            .ok_or(LineageRepoError::Binding("archive case root"))?;
        let validation = if seal.kind == "native-processing" {
            let reader = reader.ok_or(LineageRepoError::Binding("archive preparation reader"))?;
            let (filter, mut lookup) =
                RegistrationReferenceFilter::prepare(self, reader, case, &seal, cancel)?;
            let mut parents = RegistrationLookup::new(PARENT_MEMO_ENTRIES);
            let mut references = 0u64;
            let mut cache_misses = 0u64;
            let mut archive_candidates = 0u64;
            let mut proof_ns = 0u128;
            let profile =
                tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
            let mut query_batches = 0u64;
            let records = reader.prepare_verified_records(&seal, cancel, &mut |batch| {
                references += batch.len() as u64;
                let mut ids = HashSet::new();
                let mut cached = HashMap::new();
                for parent in batch {
                    filter.require_parent_scope(parent)?;
                    let id = parent.canonical_id()?;
                    if let Some((saved, answer)) = parents
                        .entries
                        .get(&id)
                        .filter(|(saved, _)| saved == *parent)
                    {
                        cached.insert(id, (saved.clone(), *answer));
                    } else if !filter.excludes(parent, &id) {
                        ids.insert(id);
                    }
                }
                let ids = ids.into_iter().collect::<Vec<_>>();
                archive_candidates += ids.len() as u64;
                let start = profile.then(std::time::Instant::now);
                let found = if ids.is_empty() {
                    HashMap::new()
                } else {
                    query_batches += ids.len().div_ceil(256) as u64;
                    lookup(&ids)?
                };
                let answers = batch
                    .iter()
                    .map(|parent| {
                        parents.get(parent, |id| {
                            cache_misses += 1;
                            if let Some((_, answer)) =
                                cached.get(id).filter(|(saved, _)| saved == *parent)
                            {
                                return Ok(*answer);
                            }
                            match found.get(id) {
                                Some(saved) if saved == *parent => Ok(true),
                                Some(_) => Err(LineageRepoError::Conflict("reference body")),
                                None => Ok(false),
                            }
                        })
                    })
                    .collect::<LineageRepoResult<Vec<_>>>()?;
                if let Some(start) = start {
                    proof_ns += start.elapsed().as_nanos();
                }
                Ok(answers)
            })?;
            tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveParentProofs",
                references, cache_misses, archive_candidates, query_batches,
                proof_ns = u64::try_from(proof_ns).unwrap_or(u64::MAX),
                "prepared archive parent proofs before the write transaction");
            Some((records, filter))
        } else {
            None
        };
        Ok(PreparedArchiveRegistration {
            case_root,
            seal,
            validation,
        })
    }

    pub fn archives(&self, case: &str, through: u64) -> LineageRepoResult<Vec<Registration>> {
        self.archives_in_scope(case, None, through)
    }

    pub fn archives_for_source(
        &self,
        case: &str,
        source: &str,
        revision: u64,
        through: u64,
    ) -> LineageRepoResult<Vec<Registration>> {
        self.archives_in_scope(case, Some((source, revision)), through)
    }

    pub(super) fn archives_in_scope(
        &self,
        case: &str,
        source: Option<(&str, u64)>,
        through: u64,
    ) -> LineageRepoResult<Vec<Registration>> {
        let mut result = Vec::new();
        let mut cursor = 0;
        let through = through.min(i64::MAX as u64);
        loop {
            let page =
                self.archive_registration_page_in_scope(case, source, cursor, through, 100)?;
            let Some(last) = page.last() else { break };
            cursor = last.sequence;
            result.extend(page);
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/archive_registration_memo.rs"]
mod tests;

const OUTPUT_QUERY_SUBJECTS: usize = 256;

fn file_output_candidates(
    case: &str,
    generation: &domain::evidence_lineage::GenerationRef,
    batch: &[super::ArchiveRegistrationInput<'_>],
) -> LineageRepoResult<Vec<String>> {
    let mut ids = HashSet::new();
    for record in batch {
        for parent in record.fixed_inputs {
            if parent.kind() == EvidenceKind::File && parent.generation() == Some(generation) {
                if parent.case_id() != case {
                    return Err(LineageRepoError::Binding("archive parent scope"));
                }
                ids.insert(parent.canonical_id()?);
            }
        }
    }
    Ok(ids.into_iter().collect())
}

/// A missing required link proves there are no SQLite outputs for this File.
/// A hit still uses the normal assertion query and graph validation. Files
/// never have archive-backed outputs in the availability graph.
fn required_output_subjects(
    conn: &rusqlite::Connection,
    case: &str,
    ids: &[String],
) -> LineageRepoResult<HashSet<String>> {
    use std::sync::OnceLock;
    static SQL: OnceLock<String> = OnceLock::new();
    let mut present = HashSet::new();
    if ids.is_empty() {
        return Ok(present);
    }
    let mut statement = conn.prepare_cached(SQL.get_or_init(|| {
        format!(
            "WITH targets(id) AS (VALUES {})
             SELECT id FROM targets WHERE EXISTS (
                 SELECT 1 FROM evidence_support_links
                 INDEXED BY idx_evidence_support_links_required_subject
                 WHERE case_id = ?1 AND required = 1 AND subject_ref_id = targets.id
             )",
            (2..=OUTPUT_QUERY_SUBJECTS + 1)
                .map(|parameter| format!("(?{parameter})"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }))?;
    for chunk in ids.chunks(OUTPUT_QUERY_SUBJECTS) {
        let ids = chunk
            .iter()
            .map(|id| Some(id.as_str()))
            .chain(std::iter::repeat_n(
                None,
                OUTPUT_QUERY_SUBJECTS - chunk.len(),
            ));
        for row in statement.query_map(
            rusqlite::params_from_iter(std::iter::once(Some(case)).chain(ids)),
            |row| row.get(0),
        )? {
            present.insert(row?);
        }
    }
    Ok(present)
}
