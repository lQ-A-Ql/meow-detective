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
    uncovered: bool,
}

impl Default for HistoricalReferenceKeys {
    fn default() -> Self {
        Self {
            hasher: RandomState::new(),
            words: Vec::new(),
            uncovered: false,
        }
    }
}

impl RegistrationReferenceFilter {
    pub(super) fn scope(&self) -> &SourceRevisionRef {
        &self.scope
    }

    pub(super) fn prepare<M: crate::CaseAccessMode>(
        repo: &EvidenceLineageRepo<'_, M>,
        history: &dyn super::PreparedArchiveLookup,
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
        let (keys, lookup) = history.prepare_reference_lookup(&scope, &registrations, cancel)?;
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

    pub(super) fn require_parent_scope(&self, parent: &EvidenceRef) -> LineageRepoResult<()> {
        if parent.kind() != EvidenceKind::File || parent.source() != Some(&self.scope) {
            return Err(LineageRepoError::Binding("archive parent scope"));
        }
        Ok(())
    }
}

impl HistoricalReferenceKeys {
    pub fn uncovered() -> Self {
        Self {
            uncovered: true,
            ..Self::default()
        }
    }

    pub fn remember(&mut self, source: &str, revision: u64, id: &str) {
        if self.uncovered {
            return;
        }
        if self.words.is_empty() {
            self.words.resize(WORDS, 0);
        }
        for bit in self.positions(source, revision, id) {
            self.words[bit / 64] |= 1 << (bit % 64);
        }
    }

    fn missing(&self, scope: &SourceRevisionRef, id: &str) -> bool {
        if self.uncovered {
            return false;
        }
        self.words.is_empty()
            || self
                .positions(&scope.source_id, scope.revision, id)
                .into_iter()
                .any(|bit| self.words[bit / 64] & (1 << (bit % 64)) == 0)
    }

    fn positions(&self, source: &str, revision: u64, id: &str) -> [usize; 4] {
        let a = self.hasher.hash_one((0u8, source, revision, id));
        let b = self.hasher.hash_one((1u8, source, revision, id)) | 1;
        std::array::from_fn(|i| (a.wrapping_add(b.wrapping_mul(i as u64)) as usize) % (64 * WORDS))
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/lineage_archive_reference_filter.rs"]
mod tests;
