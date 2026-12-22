use super::batch_pipeline::MftBatch;
use crate::parallel_enum::{batch_sink::EnumerationStats, ParallelEnumError};
use evidence_access::structure_access::MftRecord;
use source_kernel::resources::{current_pool, ResourceError, ResourcePermit, Resources};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(super) struct Budget {
    holds: Vec<ResourcePermit>,
    remaining: usize,
}

impl Budget {
    pub(super) fn reserve(&mut self, bytes: usize) -> Result<(), ParallelEnumError> {
        if bytes > self.remaining {
            let needed = bytes - self.remaining;
            let pool = current_pool();
            let available = pool.available();
            let bytes =
                needed.max((4 * 1024 * 1024).min(available.bytes.min(available.metadata) as usize));
            let hold = pool
                .try_acquire(
                    Resources {
                        bytes: bytes as u64,
                        metadata: bytes as u64,
                        ..Default::default()
                    },
                    None,
                )
                .map_err(ResourceError::into_io)?;
            self.holds.push(hold);
            self.remaining += bytes;
        }
        self.remaining -= bytes;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Scanned {
    chunks: BTreeMap<u64, (u64, Vec<MftRecord>)>,
    budget: Budget,
    pub(super) stats: EnumerationStats,
}

impl Scanned {
    pub(super) fn accept(&mut self, batch: &mut MftBatch) -> Result<(), ParallelEnumError> {
        let records = &mut batch.records;
        records.retain(|r| r.is_valid && (!r.name.is_empty() || r.record_number == 5));
        let names: usize = records.iter().map(|r| r.name.capacity()).sum();
        self.budget
            .reserve(records.capacity() * size_of::<MftRecord>() + names + size_of::<MftBatch>())?;
        let end = batch.start_record + batch.scanned_records;
        let mut next = batch.start_record;
        for record in records.iter() {
            if !(next..end).contains(&record.record_number) || record.record_number >= 1 << 48 {
                return Err(ParallelEnumError::MftParams(
                    "invalid MFT record range".into(),
                ));
            }
            next = record.record_number + 1;
            if record.is_dir {
                self.stats.dir_count += 1;
            } else {
                self.stats.file_count += 1;
                self.stats.total_size = self.stats.total_size.checked_add(record.size).ok_or(
                    ParallelEnumError::MftResourceLimit("MFT aggregate file size"),
                )?;
            }
        }
        if self
            .chunks
            .insert(batch.start_record, (end, std::mem::take(records)))
            .is_some()
        {
            return Err(ParallelEnumError::MftParams("repeated MFT chunk".into()));
        }
        Ok(())
    }

    pub(super) fn complete(mut self, total: u64) -> Result<Arena, ParallelEnumError> {
        let count = (self.stats.file_count + self.stats.dir_count) as usize;
        // Cover the destination, numeric lookup and ordered output indices during transfer.
        self.budget.reserve(count * (size_of::<Fact>() + 64))?;
        let mut arena = Arena {
            facts: Vec::with_capacity(count),
            index: HashMap::with_capacity(count),
            stats: self.stats,
            budget: self.budget,
        };
        let mut next = 0;
        for (start, (end, records)) in self.chunks {
            if next != start {
                return Err(ParallelEnumError::MftParams("MFT coverage gap".into()));
            }
            next = end;
            for mut record in records {
                if record.record_number == 5 && (record.name.is_empty() || record.name == ".") {
                    record.name = "\\".into();
                }
                arena.insert(record, false);
            }
        }
        if next != total || !arena.get(5).is_some_and(|root| root.record.is_dir) {
            return Err(ParallelEnumError::MftParams(
                "incomplete MFT or missing root".into(),
            ));
        }
        Ok(arena)
    }
}

pub(super) struct Fact {
    pub(super) record: MftRecord,
    pub(super) indexed: bool,
    pub(super) representative: Option<(u64, String, bool)>,
    pub(super) unknown_size: bool,
    pub(super) parent: Option<u64>,
}

impl Fact {
    pub(super) fn accepts(&self, sequence: u16) -> bool {
        self.indexed
            || self
                .record
                .sequence_number
                .saturating_sub(u16::from(self.record.deleted))
                == sequence
    }

    pub(super) fn name(&self) -> &str {
        self.representative
            .as_ref()
            .map_or(&self.record.name, |r| &r.1)
    }
}

pub(super) struct Arena {
    pub(super) facts: Vec<Fact>,
    pub(super) index: HashMap<u64, usize>,
    pub(super) stats: EnumerationStats,
    pub(super) budget: Budget,
}

impl Arena {
    pub(super) fn reconcile_size(
        &mut self,
        id: u64,
        size: Option<Option<u64>>,
    ) -> Result<(), ParallelEnumError> {
        let fact = &mut self.facts[self.index[&id]];
        let next = match size {
            Some(None) => return Ok(()),
            Some(Some(bytes)) => Some(bytes),
            None => None,
        };
        let previous = if fact.unknown_size {
            0
        } else {
            fact.record.size
        };
        let bytes = next.unwrap_or_default();
        self.stats.total_size = self
            .stats
            .total_size
            .checked_sub(previous)
            .and_then(|total| total.checked_add(bytes))
            .ok_or(ParallelEnumError::MftResourceLimit("external file size"))?;
        fact.record.size = bytes;
        fact.unknown_size = next.is_none();
        Ok(())
    }

    pub(super) fn insert(&mut self, record: MftRecord, indexed: bool) {
        self.index.insert(record.record_number, self.facts.len());
        self.facts.push(Fact {
            record,
            indexed,
            representative: None,
            unknown_size: false,
            parent: None,
        });
    }

    pub(super) fn get(&self, number: u64) -> Option<&Fact> {
        self.index.get(&number).map(|&i| &self.facts[i])
    }
}
