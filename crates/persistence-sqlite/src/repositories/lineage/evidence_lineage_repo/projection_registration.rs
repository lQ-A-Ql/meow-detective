use std::collections::{BTreeMap, VecDeque};

use domain::evidence_lineage::EvidenceRef;

use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

pub(super) struct RegisteredReferences {
    entries: BTreeMap<String, (EvidenceRef, usize)>,
    order: VecDeque<String>,
    bytes: usize,
    limit: usize,
}

impl RegisteredReferences {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            limit,
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
    }

    pub(super) fn take(&mut self) -> Self {
        std::mem::replace(self, Self::new(self.limit))
    }

    pub(super) fn contains(&self, id: &str, reference: &EvidenceRef) -> LineageRepoResult<bool> {
        match self.entries.get(id) {
            Some((stored, _)) if stored != reference => {
                Err(LineageRepoError::Conflict("reference body"))
            }
            entry => Ok(entry.is_some()),
        }
    }

    pub(super) fn store<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
        reference: &EvidenceRef,
    ) -> LineageRepoResult<String> {
        let id = reference.canonical_id()?;
        if self.contains(&id, reference)? {
            return Ok(id);
        }
        let json = super::storage::encode(reference)?;
        repository.store_encoded_reference(reference, &id, &json)?;
        let size = json.len()
            + id.len() * 2
            + std::mem::size_of::<EvidenceRef>()
            + std::mem::size_of::<usize>();
        if size <= self.limit {
            while self.entries.len() >= 4096 || self.bytes + size > self.limit {
                let expired = self.order.pop_front().expect("registered reference order");
                let (_, bytes) = self.entries.remove(&expired).expect("registered reference");
                self.bytes -= bytes;
            }
            self.bytes += size;
            self.order.push_back(id.clone());
            self.entries.insert(id.clone(), (reference.clone(), size));
        }
        Ok(id)
    }
}

impl Default for RegisteredReferences {
    fn default() -> Self {
        Self::new(super::MAX_LINEAGE_PAGE_BYTES as usize)
    }
}
