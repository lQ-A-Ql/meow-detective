use super::super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};
use super::{ArchiveSeal, Registration};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use std::{collections::hash_map::RandomState, hash::BuildHasher, sync::atomic::AtomicBool};

// 256 KiB, independent of record count. A positive never proves identity.
const WORDS: usize = 32 * 1024;

pub(super) struct RegistrationReferenceFilter {
    case: String,
    source: String,
    revision: u64,
    registrations: Vec<Registration>,
    hasher: RandomState,
    words: Vec<u64>,
}

impl RegistrationReferenceFilter {
    pub(super) fn prepare<M: crate::CaseAccessMode>(
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        seal: &ArchiveSeal,
        cancel: &AtomicBool,
    ) -> LineageRepoResult<Self> {
        let registrations = Self::registrations(repo, case, seal)?;
        let mut filter = Self {
            case: case.to_owned(),
            source: seal.source_id.clone(),
            revision: seal.revision,
            registrations: Vec::new(),
            hasher: RandomState::new(),
            words: vec![0; WORDS],
        };
        for registration in &registrations {
            repo.reader()?
                .visit_reference_ids(registration, cancel, &mut |id| {
                    filter.remember(id);
                })?;
        }
        filter.registrations = registrations;
        Ok(filter)
    }

    fn registrations<M: crate::CaseAccessMode>(
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<Vec<Registration>> {
        // All archive kinds participate: Reference indexes also include fixed inputs.
        Ok(repo
            .archives(case, i64::MAX as u64)?
            .into_iter()
            .filter(|entry| {
                entry.seal.source_id == seal.source_id && entry.seal.revision == seal.revision
            })
            .collect())
    }

    pub(super) fn require_current<M: crate::CaseAccessMode>(
        &self,
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<()> {
        if self.case != case
            || self.source != seal.source_id
            || self.revision != seal.revision
            || self.registrations != Self::registrations(repo, case, seal)?
        {
            return Err(LineageRepoError::ArchiveHistoryChanged);
        }
        Ok(())
    }

    pub(super) fn excludes(&self, reference: &EvidenceRef, id: &str) -> bool {
        matches!(
            reference.kind(),
            EvidenceKind::File | EvidenceKind::Artifact | EvidenceKind::Timeline
        ) && reference.source().is_some_and(|source| {
            source.case_id == self.case
                && source.source_id == self.source
                && source.revision == self.revision
        }) && self.missing(id)
    }

    pub(super) fn proves_parent<M: crate::CaseAccessMode>(
        &self,
        repo: &EvidenceLineageRepo<'_, M>,
        parent: &EvidenceRef,
        id: &str,
    ) -> LineageRepoResult<bool> {
        if parent.kind() != EvidenceKind::File
            || !parent.source().is_some_and(|source| {
                source.case_id == self.case
                    && source.source_id == self.source
                    && source.revision == self.revision
            })
        {
            return Err(LineageRepoError::Binding("archive parent scope"));
        }
        if self.missing(id) {
            return Ok(false);
        }
        match repo.archive_reference_in(&self.case, id, parent.source(), &self.registrations)? {
            Some(found) if &found == parent => Ok(true),
            Some(_) => Err(LineageRepoError::Conflict("reference body")),
            None => Ok(false),
        }
    }

    fn remember(&mut self, id: &str) {
        for bit in self.positions(id) {
            self.words[bit / 64] |= 1 << (bit % 64);
        }
    }

    fn missing(&self, id: &str) -> bool {
        self.positions(id)
            .into_iter()
            .any(|bit| self.words[bit / 64] & (1 << (bit % 64)) == 0)
    }

    fn positions(&self, id: &str) -> [usize; 4] {
        let a = self.hasher.hash_one((0u8, id));
        let b = self.hasher.hash_one((1u8, id)) | 1;
        std::array::from_fn(|i| (a.wrapping_add(b.wrapping_mul(i as u64)) as usize) % (64 * WORDS))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/lineage_archive_reference_filter.rs"]
mod tests;
