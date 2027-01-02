use std::{collections::HashMap, path::Path, sync::atomic::AtomicBool, time::Instant};

use persistence_sqlite::repositories::VerifiedArchiveRecords;

use super::super::super::{Error, Result};
use super::super::{registration, scratch::check_cancel};
use super::demand::{InputSlot, TargetDemand};
use super::demand_outputs::{CompactOutput, CompactOutputStore, OUTPUT_BUCKETS};
use super::demand_spill::TargetRowReader;

pub(super) struct EmitState {
    rows: TargetRowReader,
    ordinal: u64,
    total: u64,
    active_bucket: Option<usize>,
    loaded: HashMap<u32, Vec<CompactOutput>>,
    writer: registration::RegistrationWriter,
}

impl EmitState {
    pub(super) fn begin(
        root: &Path,
        total: u64,
        demand: TargetDemand,
        outputs: &mut CompactOutputStore,
    ) -> Result<Box<Self>> {
        let mut writer = registration::RegistrationWriter::open(root)?;
        let execution = demand
            .execution
            .clone()
            .ok_or(Error::Conflict("archive execution binding"))?;
        writer.set_execution(execution)?;
        let rows = demand.into_reader()?;
        let loaded = if outputs.is_spilled() {
            HashMap::new()
        } else {
            outputs.load_all()?
        };
        Ok(Box::new(Self {
            rows,
            ordinal: 0,
            total,
            active_bucket: None,
            loaded,
            writer,
        }))
    }

    pub(super) fn advance(
        &mut self,
        parent_matched: &[bool],
        subject_matched: &[bool],
        outputs: &mut CompactOutputStore,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let spilled = outputs.is_spilled();
        let mut rows_since_check = 0usize;
        let mut bytes_since_check = 0usize;
        loop {
            check_cancel(cancel)?;
            if spilled {
                let b = ((self.ordinal.saturating_mul(OUTPUT_BUCKETS as u64)) / self.total.max(1))
                    .min((OUTPUT_BUCKETS - 1) as u64) as usize;
                if self.active_bucket != Some(b) {
                    self.loaded = outputs.load_bucket(b)?;
                    self.active_bucket = Some(b);
                }
            }
            let Some(row) = self.rows.next_row()? else {
                break;
            };
            let est_bytes = (row.exec_key.len() + row.exec_ver.len())
                .saturating_add(row.slots.len().saturating_mul(8));
            let hist_parents = row
                .slots
                .iter()
                .map(|slot| matches!(*slot, InputSlot::Parent(idx) if parent_matched[idx as usize]))
                .collect();
            let archived = subject_matched[row.subject_idx as usize].then(|| {
                self.loaded
                    .get(&row.subject_idx)
                    .map_or(&[][..], Vec::as_slice)
            });
            let subj = &self.rows.subjects()[row.subject_idx as usize];
            self.writer.push_compact_row(
                self.rows.generation(),
                &row.exec_key,
                &row.exec_ver,
                subj.kind,
                &subj.local_id,
                &row.slots,
                self.rows.parents(),
                self.rows.other_inputs(),
                hist_parents,
                archived,
                outputs.generations(),
            )?;
            self.ordinal += 1;
            rows_since_check += 1;
            bytes_since_check = bytes_since_check.saturating_add(est_bytes);
            if rows_since_check >= 32 || bytes_since_check >= 256 * 1024 {
                rows_since_check = 0;
                bytes_since_check = 0;
                if until.is_some_and(|end| Instant::now() >= end) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub(super) fn finish(self, expected: u64) -> Result<Box<dyn VerifiedArchiveRecords>> {
        Ok(Box::new(self.writer.finish(expected)?))
    }
}
