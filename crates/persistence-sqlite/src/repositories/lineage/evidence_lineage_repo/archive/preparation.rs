use std::{collections::HashSet, sync::atomic::AtomicBool, time::Instant};

use domain::evidence_lineage::EvidenceRef;

use super::{
    reference_filter::RegistrationReferenceFilter,
    register_support::{RegistrationLookup, PARENT_MEMO_ENTRIES},
    ArchiveRecordVerification, ArchiveSeal, HistoricalReferenceLookup, LineageRepoError,
    LineageRepoResult, PreparedArchiveHistory, PreparedArchiveRegistration, VerifiedArchive,
};

pub struct ArchiveRegistrationPreparation {
    pub(super) case_root: std::path::PathBuf,
    pub(super) seal: ArchiveSeal,
    pub(super) verification: Box<dyn ArchiveRecordVerification>,
    pub(super) verified: Option<VerifiedArchive>,
    pub(super) processing: Option<Processing>,
}

pub(super) struct Processing {
    pub(super) history: PreparedArchiveHistory,
    pub(super) filter: RegistrationReferenceFilter,
    pub(super) lookup: Box<HistoricalReferenceLookup>,
    pub(super) proofs: ParentProofs,
}

pub(super) struct ParentProofs {
    memo: RegistrationLookup<bool>,
    references: u64,
    misses: u64,
    candidates: u64,
    batches: u64,
    elapsed: u128,
}

impl ParentProofs {
    pub(super) fn new() -> Self {
        Self {
            memo: RegistrationLookup::new(PARENT_MEMO_ENTRIES),
            references: 0,
            misses: 0,
            candidates: 0,
            batches: 0,
            elapsed: 0,
        }
    }

    fn verify(
        &mut self,
        batch: &[&EvidenceRef],
        filter: &RegistrationReferenceFilter,
        lookup: &mut HistoricalReferenceLookup,
    ) -> LineageRepoResult<Vec<bool>> {
        let start = Instant::now();
        self.references += batch.len() as u64;
        let mut ids = HashSet::new();
        let mut answers = Vec::with_capacity(batch.len());
        for parent in batch {
            filter.require_parent_scope(parent)?;
            let id = parent.canonical_id_str();
            let hit = self
                .memo
                .entries
                .get(id)
                .filter(|(saved, _)| saved == *parent);
            answers.push(hit.map(|(_, answer)| *answer));
            if hit.is_none() && !filter.excludes(parent, id) {
                ids.insert(id.to_owned());
            }
        }
        let ids = ids.into_iter().collect::<Vec<_>>();
        self.candidates += ids.len() as u64;
        self.batches += ids.len().div_ceil(256) as u64;
        let found = if ids.is_empty() {
            Default::default()
        } else {
            lookup(&ids)?
        };
        let results = batch
            .iter()
            .zip(answers)
            .map(|(parent, cached)| {
                if let Some(answer) = cached {
                    return Ok(answer);
                }
                self.memo.get(parent, |id| {
                    self.misses += 1;
                    match found.get(id) {
                        Some(saved) if saved.matches(parent) => Ok(true),
                        Some(_) => Err(LineageRepoError::Conflict("reference body")),
                        None => Ok(false),
                    }
                })
            })
            .collect();
        self.elapsed += start.elapsed().as_nanos();
        results
    }
}

impl ArchiveRegistrationPreparation {
    pub fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> LineageRepoResult<bool> {
        self.advance_with_runner(cancel, until, &super::SerialArchiveWorkRunner)
    }

    pub fn advance_with_runner(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        runner: &dyn super::ArchiveWorkRunner,
    ) -> LineageRepoResult<bool> {
        if self.verified.is_some() {
            return Ok(true);
        }
        self.verified = if let Some(processing) = &mut self.processing {
            self.verification.advance_with_runner(
                cancel,
                until,
                &mut |batch| {
                    processing
                        .proofs
                        .verify(batch, &processing.filter, &mut *processing.lookup)
                },
                &mut |subjects| {
                    super::register_support::preload_archive_subjects(
                        processing.history.lookup.as_ref(),
                        &processing.filter,
                        subjects,
                    )
                },
                runner,
            )?
        } else {
            self.verification.advance_with_runner(
                cancel,
                until,
                &mut |_| Err(LineageRepoError::Binding("namespace analysis parents")),
                &mut |_| Err(LineageRepoError::Binding("namespace analysis subjects")),
                runner,
            )?
        };
        Ok(self.verified.is_some())
    }

    pub fn finish(self) -> LineageRepoResult<PreparedArchiveRegistration> {
        let verified = self
            .verified
            .ok_or(LineageRepoError::Binding("incomplete archive registration"))?;
        let (validation, lookup) = match (self.processing, verified.processing) {
            (Some(done), Some(records)) => {
                tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveParentProofs",
                    references=done.proofs.references, cache_misses=done.proofs.misses,
                    archive_candidates=done.proofs.candidates, query_batches=done.proofs.batches,
                    proof_ns=done.proofs.elapsed as u64, "prepared archive parent proofs before the write transaction");
                (Some((records, done.filter)), Some(done.history))
            }
            (None, None) if self.seal.kind == "namespace" => (None, None),
            _ => return Err(LineageRepoError::Binding("archive verification type")),
        };
        Ok(PreparedArchiveRegistration {
            case_root: self.case_root,
            seal: self.seal,
            proof: verified.proof,
            validation,
            lookup,
        })
    }
}
