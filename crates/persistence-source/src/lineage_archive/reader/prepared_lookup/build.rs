use std::{rc::Rc, sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::SourceReadSnapshot;

use super::super::super::{check_cancel, history::HistoryKeys, scan};
use super::{Error, Index, Registration, Result};

pub(super) struct PendingArchive {
    pub(super) registration: Registration,
    pub(super) snapshot: SourceReadSnapshot,
    verifier: Option<scan::IndexVerification>,
    filter: Option<HistoryKeys>,
    reused_filter: Option<Rc<HistoryKeys>>,
    pub(super) scanned_families: u64,
    pub(super) logical_kv_bytes: u64,
}

impl PendingArchive {
    pub(super) fn new(
        registration: Registration,
        snapshot: SourceReadSnapshot,
        cached_verified: Option<Option<Rc<HistoryKeys>>>,
        allocated_filter: Option<HistoryKeys>,
    ) -> Self {
        match cached_verified {
            Some(reused_filter) => Self {
                registration,
                snapshot,
                verifier: None,
                filter: None,
                reused_filter,
                scanned_families: 0,
                logical_kv_bytes: 0,
            },
            None => Self {
                registration,
                snapshot,
                verifier: Some(scan::IndexVerification::default()),
                filter: allocated_filter,
                reused_filter: None,
                scanned_families: 0,
                logical_kv_bytes: 0,
            },
        }
    }

    pub(super) fn advance(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let Some(verifier) = &mut self.verifier else {
            return Ok(true);
        };
        let seal = &self.registration.seal;
        let is_namespace = seal.kind == "namespace";
        let check = || check_cancel(cancel);
        let digest = verifier.advance_digest_with(
            &self.snapshot,
            &seal.storage_key,
            seal.count,
            until,
            &check,
            |index, id, _| {
                if !matches!(
                    index,
                    Index::Version | Index::Head | Index::Reference | Index::BySubject
                ) {
                    return Ok(());
                }
                if is_namespace && index == Index::BySubject {
                    return Ok(());
                }
                if let Some(filter) = &mut self.filter {
                    filter.remember(index, id);
                }
                Ok(())
            },
        )?;
        let Some(digest) = digest else {
            return Ok(false);
        };
        if digest != seal.index_digest {
            return Err(Error::Conflict("archive lookup index"));
        }
        let (families, bytes) = verifier.take_stats();
        self.scanned_families = families;
        self.logical_kv_bytes = bytes;
        self.verifier = None;
        Ok(true)
    }

    pub(super) fn finish(self) -> Option<Rc<HistoryKeys>> {
        self.filter.map(Rc::new).or(self.reused_filter)
    }
}
