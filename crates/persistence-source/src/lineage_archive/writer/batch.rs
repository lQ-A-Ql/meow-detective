use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, OnceLock},
    time::Instant,
};

use persistence_sqlite::repositories::{ArchiveWorkRunner, HistoricalAssertion};

use super::super::{
    merkle, reader::scratch::check_cancel, visit_indexes, Error, Index, NativeRecord, Result,
};
use super::ArchiveWriter;

struct EncodedRecord {
    ordinal: u64,
    bytes: Vec<u8>,
    hash: [u8; 32],
    indexes: Vec<(Vec<u8>, [u8; 8])>,
}

impl ArchiveWriter {
    /// Append a validated ordered batch, offloading JSON serialization, Merkle leaf
    /// hashing, and index-key encoding onto `runner` while keeping ordering, conflict
    /// checks, and buffer writes sequential.
    pub fn append_batch_with_runner(
        &mut self,
        mut records: Vec<NativeRecord>,
        mut history: impl FnMut(Index, &str) -> Result<Option<HistoricalAssertion>>,
        cancel: &AtomicBool,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        if self.prepared.is_some() || records.len() == 1 {
            for record in records {
                check_cancel(cancel)?;
                self.append_with_assertion_history(record, &mut history)?;
            }
            return Ok(());
        }
        if self.sealing.is_some() {
            return Err(Error::Conflict("archive already sealing"));
        }
        let lookup_started = self.buffer.profile.then(Instant::now);
        self.resolve_batch_history(&mut records, &mut history, cancel)?;
        if let Some(started) = lookup_started {
            self.lookup_ns += started.elapsed().as_nanos();
        }
        let base = self.tree.count;
        if base.checked_add(records.len() as u64).is_none() {
            return Err(Error::Limit("archive record count"));
        }
        let encode_started = self.buffer.profile.then(Instant::now);
        let slots = self.encode_batch_parallel(&records, base, cancel, runner)?;
        if let Some(started) = encode_started {
            self.encode_ns += started.elapsed().as_nanos();
        }
        check_cancel(cancel)?;
        self.commit_encoded_batch(records, slots)
    }

    fn resolve_batch_history(
        &self,
        records: &mut [NativeRecord],
        history: &mut impl FnMut(Index, &str) -> Result<Option<HistoricalAssertion>>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut batch_heads: HashMap<String, usize> = HashMap::new();
        let mut batch_versions: HashMap<String, usize> = HashMap::new();
        for idx in 0..records.len() {
            check_cancel(cancel)?;
            if records[idx].execution.verification().receipt() != &self.receipt {
                return Err(Error::Conflict("archive execution receipt"));
            }
            let identity = records[idx].version.identity().clone();
            let content_sha256 = records[idx].version.content_sha256().to_owned();
            let relation = records[idx].relation;
            let head = self.lookup_with_batch(
                records,
                idx,
                &batch_heads,
                &batch_versions,
                Index::Head,
                identity.logical_key(),
                &identity,
                relation,
                history,
            )?;
            records[idx].previous = head.as_ref().map(|entry| entry.identity.clone());
            let prior = if head
                .as_ref()
                .is_some_and(|entry| entry.identity.version_id() == identity.version_id())
            {
                head
            } else {
                self.lookup_with_batch(
                    records,
                    idx,
                    &batch_heads,
                    &batch_versions,
                    Index::Version,
                    identity.version_id(),
                    &identity,
                    relation,
                    history,
                )?
            };
            if prior.as_ref().is_some_and(|entry| {
                entry.identity != identity
                    || entry.content_sha256 != content_sha256
                    || entry.relation != relation
            }) {
                return Err(Error::Conflict("archive version content or relation"));
            }
            records[idx].first_publication = prior.is_none();
            batch_heads.insert(identity.logical_key().to_owned(), idx);
            batch_versions.insert(identity.version_id().to_owned(), idx);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn lookup_with_batch(
        &self,
        records: &[NativeRecord],
        current_idx: usize,
        batch_heads: &HashMap<String, usize>,
        batch_versions: &HashMap<String, usize>,
        index: Index,
        key: &str,
        identity: &domain::evidence_lineage::AssertionIdentity,
        relation: domain::evidence_lineage::LineageRelationKind,
        history: &mut impl FnMut(Index, &str) -> Result<Option<HistoricalAssertion>>,
    ) -> Result<Option<HistoricalAssertion>> {
        let local = if index == Index::Head {
            batch_heads.get(key)
        } else {
            batch_versions.get(key)
        };
        if let Some(&prev_idx) = local {
            let prev = &records[prev_idx];
            if prev.version.identity().version_id() == identity.version_id()
                && (prev.version != records[current_idx].version || prev.relation != relation)
            {
                return Err(Error::Conflict("archive version content or relation"));
            }
            return Ok(Some(HistoricalAssertion {
                identity: prev.version.identity().clone(),
                content_sha256: prev.version.content_sha256().to_owned(),
                relation: prev.relation,
            }));
        }
        if let Some(existing) = self.lookup(index, key)? {
            if existing.version.identity().version_id() == identity.version_id()
                && (existing.version != records[current_idx].version
                    || existing.relation != relation)
            {
                return Err(Error::Conflict("archive version content or relation"));
            }
            return Ok(Some(HistoricalAssertion {
                identity: existing.version.identity().clone(),
                content_sha256: existing.version.content_sha256().to_owned(),
                relation: existing.relation,
            }));
        }
        history(index, key)
    }

    fn encode_batch_parallel(
        &self,
        records: &[NativeRecord],
        base: u64,
        cancel: &AtomicBool,
        runner: &dyn ArchiveWorkRunner,
    ) -> Result<Vec<OnceLock<Result<EncodedRecord>>>> {
        let slots: Vec<OnceLock<Result<EncodedRecord>>> =
            (0..records.len()).map(|_| OnceLock::new()).collect();
        let manifest = &self.manifest;
        let keys = &self.keys;
        runner.run_indexed(records.len(), cancel, &|idx| {
            let ordinal = base + idx as u64 + 1;
            let result = (|| -> Result<EncodedRecord> {
                let record = &records[idx];
                let bytes = serde_json::to_vec(record)?;
                let hash = merkle::leaf(manifest, ordinal, &bytes);
                let ordinal_bytes = ordinal.to_be_bytes();
                let mut indexes = Vec::with_capacity(6);
                visit_indexes(record, |index, id| {
                    indexes.push((keys.index_key(index, id, ordinal)?, ordinal_bytes));
                    Ok(())
                })?;
                Ok(EncodedRecord {
                    ordinal,
                    bytes,
                    hash,
                    indexes,
                })
            })();
            let _ = slots[idx].set(result);
        });
        Ok(slots)
    }

    fn commit_encoded_batch(
        &mut self,
        records: Vec<NativeRecord>,
        slots: Vec<OnceLock<Result<EncodedRecord>>>,
    ) -> Result<()> {
        let started = self.buffer.profile.then(Instant::now);
        let before_flush = self.buffer.flush_ns;
        let buffer = &mut self.buffer;
        let store = &self.store;
        let keys = &self.keys;
        for (record, slot) in records.into_iter().zip(slots) {
            let encoded = slot
                .into_inner()
                .ok_or(Error::Database(persistence_sqlite::DbError::ReadCancelled))??;
            buffer.put(store, keys.record_key(encoded.ordinal), encoded.bytes)?;
            let buf_slot = (buffer.batches, buffer.actions.len() - 1);
            for (key, value) in encoded.indexes {
                buffer.put(store, key, value.to_vec())?;
            }
            self.tree.append(encoded.hash, |level, position, value| {
                buffer.put(store, keys.node_key(level, position), value.to_vec())
            })?;
            self.lookups
                .record(&record, encoded.ordinal, buf_slot, buffer.batches);
            if let Some(targets) = &mut self.sealed_targets {
                if !targets.push_native(&record) || targets.overflowed() {
                    self.sealed_targets = None;
                }
            }
        }
        if let Some(started) = started {
            self.write_record_ns += started
                .elapsed()
                .as_nanos()
                .saturating_sub(buffer.flush_ns - before_flush);
        }
        Ok(())
    }
}
