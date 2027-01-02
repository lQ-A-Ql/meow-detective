use std::{sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::SourceReadSnapshot;
use rusqlite::{params, Transaction};

use super::super::super::{family, history, scan};
use super::references::ReferenceViews;
use super::{check_cancel, family_code, records::RecordWindow, Error, Index, Registration, Result};

pub(super) struct PendingArchive {
    pub(super) registration: Registration,
    pub(super) snapshot: SourceReadSnapshot,
    indexes: Option<scan::IndexScan>,
    counts: [u64; 2],
    verified_family: usize,
    after: Option<Vec<u8>>,
    records: scan::RecordScan,
    pub(super) filter: Option<history::HistoryKeys>,
}

impl PendingArchive {
    pub(super) fn new(
        registration: Registration,
        snapshot: SourceReadSnapshot,
        verified: bool,
        filter: Option<history::HistoryKeys>,
    ) -> Self {
        Self {
            registration,
            snapshot,
            indexes: (!verified).then(scan::IndexScan::new),
            counts: [0; 2],
            verified_family: 0,
            after: None,
            records: scan::RecordScan::default(),
            filter,
        }
    }

    pub(super) fn advance(
        &mut self,
        tx: &Transaction<'_>,
        slot: usize,
        window: &mut RecordWindow,
        references: &mut ReferenceViews,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        if !self.index_locations(tx, slot, references, cancel, until)? {
            return Ok(false);
        }
        let seal = &self.registration.seal;
        let mut insert = tx.prepare_cached("INSERT INTO inspection VALUES(?1,?2,?3,?4)")?;
        let mut fields = Vec::new();
        let mut assertion = Vec::new();
        self.records
            .advance(&self.snapshot, seal, until, |ordinal, bytes| {
                check_cancel(cancel)?;
                window.warm(slot, ordinal, seal.count, bytes);
                super::inspect::project(bytes, &seal.receipt_id, &mut fields, &mut assertion)?;
                insert.execute(params![slot, ordinal, &fields, &assertion])?;
                Ok(())
            })
    }

    fn index_locations(
        &mut self,
        tx: &Transaction<'_>,
        slot: usize,
        references: &mut ReferenceViews,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let seal = &self.registration.seal;
        let mut insert = tx.prepare_cached(
            "INSERT INTO locations(family,id,archive,ordinal) VALUES(?1,?2,?3,?4)",
        )?;
        let fields = [
            Index::Version,
            Index::Head,
            Index::Reference,
            Index::BySubject,
        ];
        let mut visit = |name: &str, key: &[u8], value: &[u8]| {
            check_cancel(cancel)?;
            if name == "lineage.merkle.v1" {
                return Ok(());
            }
            let id = history::history_id(name, &seal.storage_key, seal.count, key, value)?;
            if let Some(index) = fields.iter().copied().find(|&index| name == family(index)) {
                let code = match index {
                    Index::Head => super::assertions::HEAD,
                    _ => family_code(index).expect("indexed archive family"),
                };
                if index == Index::Reference {
                    references.remember(seal, &id);
                }
                if let Some(filter) = &mut self.filter {
                    filter.remember(index, &id);
                }
                let ordinal = u64::from_be_bytes(
                    value
                        .try_into()
                        .map_err(|_| Error::Conflict("archive index ordinal"))?,
                );
                insert.execute(params![code, id, slot, ordinal])?;
            }
            if name == family(Index::Head) || name == family(Index::Version) {
                let i = usize::from(name == family(Index::Version));
                self.counts[i] = self.counts[i]
                    .checked_add(1)
                    .ok_or(Error::Limit("archive index count"))?;
            }
            Ok(())
        };
        if let Some(indexes) = &mut self.indexes {
            if !indexes.advance(&self.snapshot, &seal.storage_key, until, &mut visit)? {
                return Ok(false);
            }
            let digest = self.indexes.take().expect("completed index scan").finish();
            if digest != seal.index_digest || self.counts != [seal.count; 2] {
                return Err(Error::Conflict("archive lookup index"));
            }
            self.verified_family = fields.len();
        } else {
            while let Some(&index) = fields.get(self.verified_family) {
                let name = family(index);
                if !scan::scan_until(
                    &self.snapshot,
                    name,
                    &seal.storage_key,
                    &mut self.after,
                    until,
                    |key, value| visit(name, key, value),
                )? {
                    return Ok(false);
                }
                self.verified_family += 1;
            }
        }
        if self.counts != [seal.count; 2] {
            return Err(Error::Conflict("archive lookup index"));
        }
        Ok(true)
    }
}
