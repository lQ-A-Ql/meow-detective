use super::super::{
    audit, reference_validation, storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult,
    ProjectionExecutionAuthority,
};
use super::{
    preparation::{ArchiveRegistrationPreparation, ParentProofs, Processing},
    reference_filter::RegistrationReferenceFilter,
    register_support::{
        archive_output_candidates, registration_batch, validate_archive_fixed_inputs, FileParent,
        RegistrationBatch, RegistrationLookup, OUTPUT_QUERY_SUBJECTS, PARENT_MEMO_ENTRIES,
    },
    ArchiveSeal, PreparedArchiveRegistration, Registration,
};
use crate::repositories::AuditAction;
use rusqlite::params;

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
        if let Some(lookup) = &prepared.lookup {
            lookup.require_current(self, case)?;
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
        drop(prepared.hold_for_commit()?);
        if let Some((records, filter)) = &prepared.validation {
            filter.require_current(self, &claim.case_id, seal)?;
            let lookup = prepared
                .lookup
                .as_ref()
                .ok_or(LineageRepoError::Binding("archive lookup preparation"))?;
            lookup.require_current(self, &claim.case_id)?;
            authority
                .validation
                .begin_archive_case(self, &claim.case_id)?;
            let previous = self.archive_lookup.replace(Some((
                claim.case_id.clone(),
                std::rc::Rc::clone(&lookup.lookup),
            )));
            let validation = self.validate_archive_registration_records(
                tx,
                authority,
                records.as_ref(),
                cancel,
                catalog_contains,
            );
            self.archive_lookup.replace(previous);
            authority.validation.end_archive_case();
            validation?;
            lookup.lookup.require_verified_epoch()?;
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
        records: &dyn super::VerifiedArchiveRecords,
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
        let mut parents = RegistrationLookup::new(PARENT_MEMO_ENTRIES);
        let execution = records
            .execution()
            .ok_or(LineageRepoError::Binding("archive execution binding"))?;
        authority.require_link(tx.transaction(), execution)?;
        let generation = execution.verification().receipt().generation();
        if generation.case_id() != authority.claim.case_id {
            return Err(LineageRepoError::Binding("archive execution case"));
        }

        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let mut probe_elapsed = std::time::Duration::ZERO;
        let mut probe_batches = 0;
        let mut probe_subjects = 0;
        let mut probe_hits = 0;
        let mut reference_hits = 0;
        let mut stats = super::required_inputs::QueryStats::default();
        let result = records.visit_batches(&mut |batch| {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(LineageRepoError::Database(crate::DbError::ReadCancelled));
            }
            let case = generation.case_id();
            let ids = archive_output_candidates(case, generation, batch)?;
            super::register_support::require_object_publications(self.conn, generation, batch)?;
            let started = profile.then(std::time::Instant::now);
            let mut present = registration_batch(self.conn, case, &ids)?;
            if let Some(start) = started {
                probe_elapsed += start.elapsed();
                probe_batches += ids.len().div_ceil(OUTPUT_QUERY_SUBJECTS);
                probe_subjects += ids.len();
                probe_hits += present.outputs.len();
                reference_hits += present.references.len();
            }
            present.visit_assertions(self, case, batch, &mut stats, |current, record| {
                self.validate_archive_registration_record(
                    authority,
                    record,
                    generation,
                    cancel,
                    &catalog_contains,
                    &mut parents,
                    current,
                )
            })
        });
        stats.report();
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationProbe",
            succeeded = result.is_ok(), probe_batches, probe_subjects, probe_hits, reference_hits,
            probe_ns = probe_elapsed.as_nanos() as u64, "probed file outputs in archive registration");
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_archive_registration_record(
        &self,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        record: &super::ArchiveRegistrationInput<'_>,
        generation: &domain::evidence_lineage::GenerationRef,
        cancel: &std::sync::atomic::AtomicBool,
        catalog_contains: &impl Fn(&str) -> LineageRepoResult<bool>,
        parents: &mut RegistrationLookup<FileParent>,
        current: &RegistrationBatch,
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
        if record.fixed_inputs.len() != record.historical_parents.len() {
            return Err(LineageRepoError::Conflict("archive parent proofs"));
        }
        let proved_files = validate_archive_fixed_inputs(
            self,
            authority,
            record,
            generation,
            catalog_contains,
            parents,
            current,
        )?;
        authority.validation.require_receipt_inputs(self, subject)?;
        let subject_id = subject.canonical_id_str();
        let previous = current.references.get(subject_id);
        if previous.is_some_and(|body| body != subject) {
            return Err(LineageRepoError::Conflict("reference body"));
        }
        if previous.is_some() || record.historical_outputs.is_some() {
            authority.validation.require_available_archive_subject(
                self,
                subject,
                current.outputs.contains(subject_id),
                &proved_files,
                record
                    .historical_outputs
                    .map(|outputs| current.assertions.resolve(outputs))
                    .transpose()?,
            )?;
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
        let mut preparation =
            self.start_archive_registration(case, seal, cancel, self.reader()?)?;
        preparation.advance(cancel, None)?;
        preparation.finish()
    }

    pub(in super::super) fn start_archive_registration(
        &self,
        case: &str,
        seal: ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
        reader: &dyn super::ArchiveRead,
    ) -> LineageRepoResult<ArchiveRegistrationPreparation> {
        let case_root = crate::connection::case_root_from_connection(self.conn)?
            .ok_or(LineageRepoError::Binding("archive case root"))?;
        let (verification, processing) = if seal.kind == "native-processing" {
            let source_registrations =
                self.archives_for_source(case, &seal.source_id, seal.revision, i64::MAX as u64)?;
            let registrations = std::rc::Rc::new(self.archives(case, i64::MAX as u64)?);
            let history = super::PreparedArchiveHistory {
                lookup: reader.prepare_scoped_lookup(&registrations, &[], cancel)?,
                registrations,
            };
            let (filter, ref_lookup) = RegistrationReferenceFilter::prepare(
                self,
                history.lookup.as_ref(),
                case,
                &seal,
                cancel,
            )?;
            let verification = reader.start_processing_verification(
                &seal,
                case,
                &history.lookup,
                &source_registrations,
            )?;
            (
                verification,
                Some(Processing {
                    history,
                    filter,
                    lookup: ref_lookup,
                    proofs: ParentProofs::new(),
                }),
            )
        } else if seal.kind == "namespace" {
            (reader.start_verification(&seal)?, None)
        } else {
            return Err(LineageRepoError::Binding("archive kind"));
        };
        Ok(ArchiveRegistrationPreparation {
            case_root,
            seal,
            verification,
            verified: None,
            processing,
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
#[path = "../../../../../tests/unit/archive_registration_memo.rs"]
mod tests;
