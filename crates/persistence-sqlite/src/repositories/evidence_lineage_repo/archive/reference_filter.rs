use super::super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};
use super::{ArchiveSeal, HistoricalReferenceLookup, Registration};
use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef},
    structure::SourceRevisionRef,
};
use std::{
    collections::hash_map::RandomState, hash::BuildHasher, rc::Rc, sync::atomic::AtomicBool,
};

// 2 MiB per preparation session, independent of sources and records.
// A positive never proves identity and is always resolved against the exact scope.
const WORDS: usize = 256 * 1024;

pub(super) struct RegistrationReferenceFilter {
    scope: SourceRevisionRef,
    registrations: Vec<Registration>,
    keys: Rc<HistoricalReferenceKeys>,
}

#[derive(Clone)]
pub struct HistoricalReferenceKeys {
    hasher: RandomState,
    words: Vec<u64>,
}

impl Default for HistoricalReferenceKeys {
    fn default() -> Self {
        Self {
            hasher: RandomState::new(),
            words: Vec::new(),
        }
    }
}

impl RegistrationReferenceFilter {
    pub(super) fn prepare<M: crate::CaseAccessMode>(
        repo: &EvidenceLineageRepo<'_, M>,
        reader: &dyn super::ArchiveRead,
        case: &str,
        seal: &ArchiveSeal,
        cancel: &AtomicBool,
    ) -> LineageRepoResult<(Self, Box<HistoricalReferenceLookup>)> {
        let registrations = Self::registrations(repo, case, seal)?;
        let scope = domain::structure::SourceRevisionRef {
            case_id: case.to_owned(),
            source_id: seal.source_id.clone(),
            revision: seal.revision,
        };
        let (keys, lookup) = reader.prepare_reference_lookup(&scope, &registrations, cancel)?;
        Ok((
            Self {
                scope,
                registrations,
                keys,
            },
            lookup,
        ))
    }

    fn registrations<M: crate::CaseAccessMode>(
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<Vec<Registration>> {
        // All archive kinds participate: Reference indexes also include fixed inputs.
        repo.archives_for_source(case, &seal.source_id, seal.revision, i64::MAX as u64)
    }

    pub(super) fn require_current<M: crate::CaseAccessMode>(
        &self,
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        seal: &ArchiveSeal,
    ) -> LineageRepoResult<()> {
        if self.scope.case_id != case
            || self.scope.source_id != seal.source_id
            || self.scope.revision != seal.revision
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
        ) && (reference.source() == Some(&self.scope))
            && self.keys.missing(&self.scope, id)
    }

    pub(super) fn proves_parent(
        &self,
        lookup: &mut HistoricalReferenceLookup,
        parent: &EvidenceRef,
        id: &str,
    ) -> LineageRepoResult<bool> {
        if parent.kind() != EvidenceKind::File || parent.source() != Some(&self.scope) {
            return Err(LineageRepoError::Binding("archive parent scope"));
        }
        if self.keys.missing(&self.scope, id) {
            return Ok(false);
        }
        match lookup(id)? {
            Some(found) if found == *parent => Ok(true),
            Some(_) => Err(LineageRepoError::Conflict("reference body")),
            None => Ok(false),
        }
    }
}

impl HistoricalReferenceKeys {
    pub fn remember(&mut self, scope: &SourceRevisionRef, id: &str) {
        if self.words.is_empty() {
            self.words.resize(WORDS, 0);
        }
        for bit in self.positions(scope, id) {
            self.words[bit / 64] |= 1 << (bit % 64);
        }
    }

    fn missing(&self, scope: &SourceRevisionRef, id: &str) -> bool {
        self.words.is_empty()
            || self
                .positions(scope, id)
                .into_iter()
                .any(|bit| self.words[bit / 64] & (1 << (bit % 64)) == 0)
    }

    fn positions(&self, scope: &SourceRevisionRef, id: &str) -> [usize; 4] {
        let a = self
            .hasher
            .hash_one((0u8, &scope.case_id, &scope.source_id, scope.revision, id));
        let b = self
            .hasher
            .hash_one((1u8, &scope.case_id, &scope.source_id, scope.revision, id))
            | 1;
        std::array::from_fn(|i| (a.wrapping_add(b.wrapping_mul(i as u64)) as usize) % (64 * WORDS))
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/lineage_archive_reference_filter.rs"]
mod tests;
