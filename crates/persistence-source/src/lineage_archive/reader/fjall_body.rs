use std::{sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::SourceReadSnapshot;
use persistence_sqlite::repositories::ArchiveSeal;

use super::super::{scan::RecordScan, Error, Result};
use super::{cache::ProofNodes, scratch::check_cancel, verified_record_with};

const DENSE_BODY_RATIO: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BodyMode {
    Sparse,
    Dense,
}

impl BodyMode {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Sparse => "sparse",
            Self::Dense => "dense",
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct BodyReadStats {
    pub(super) mode: Option<BodyMode>,
    pub(super) read_records: u64,
    pub(super) logical_bytes: u64,
}

pub(super) fn choose_body_mode(ordinals_len: usize, seal_count: u64) -> BodyMode {
    if ordinals_len > 0 && ordinals_len.saturating_mul(DENSE_BODY_RATIO) as u64 >= seal_count {
        BodyMode::Dense
    } else {
        BodyMode::Sparse
    }
}

/// Read selected unique ascending ordinals using sparse Merkle proofs or one
/// full sequential `RecordScan` (proving sequence, count, and Merkle root).
/// Callers must discard buffered outputs if an error is returned.
pub(super) fn read_archive_records(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    ordinals: &[u64],
    proof_nodes: &mut ProofNodes,
    cancel: &AtomicBool,
    mut on_record: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<BodyReadStats> {
    if ordinals.is_empty() {
        return Ok(BodyReadStats::default());
    }
    match choose_body_mode(ordinals.len(), seal.count) {
        BodyMode::Sparse => {
            let scope = proof_nodes.scope(&seal.storage_key);
            let mut stats = BodyReadStats {
                mode: Some(BodyMode::Sparse),
                ..Default::default()
            };
            for &ordinal in ordinals {
                check_cancel(cancel)?;
                let (bytes, _) =
                    verified_record_with(snapshot, seal, ordinal, |level, position, width| {
                        proof_nodes.get((scope, level, position), width, || {
                            super::proof_node(snapshot, seal, level, position)
                        })
                    })?;
                stats.read_records += 1;
                stats.logical_bytes = stats.logical_bytes.saturating_add(bytes.len() as u64);
                on_record(ordinal, &bytes)?;
            }
            Ok(stats)
        }
        BodyMode::Dense => {
            let mut reader = DenseRecordReader::new(seal);
            let done = reader.advance(snapshot, ordinals, cancel, None, &mut on_record)?;
            debug_assert!(done);
            Ok(reader.stats)
        }
    }
}

/// Resumable sequential `RecordScan` that dispatches selected ascending ordinals
/// while proving the archive's complete sequence, count, and Merkle root.
pub(super) struct DenseRecordReader {
    seal: ArchiveSeal,
    scan: RecordScan,
    pos: usize,
    pub(super) stats: BodyReadStats,
}

impl DenseRecordReader {
    pub(super) fn new(seal: &ArchiveSeal) -> Self {
        Self {
            seal: seal.clone(),
            scan: RecordScan::default(),
            pos: 0,
            stats: BodyReadStats {
                mode: Some(BodyMode::Dense),
                ..Default::default()
            },
        }
    }

    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        ordinals: &[u64],
        cancel: &AtomicBool,
        until: Option<Instant>,
        mut on_record: impl FnMut(u64, &[u8]) -> Result<()>,
    ) -> Result<bool> {
        let mut rows = 0usize;
        let done = self
            .scan
            .advance(snapshot, &self.seal, until, |ordinal, bytes| {
                if rows.is_multiple_of(32) {
                    check_cancel(cancel)?;
                }
                rows += 1;
                self.stats.read_records += 1;
                self.stats.logical_bytes =
                    self.stats.logical_bytes.saturating_add(bytes.len() as u64);
                if self.pos < ordinals.len() && ordinals[self.pos] == ordinal {
                    on_record(ordinal, bytes)?;
                    self.pos += 1;
                }
                Ok(())
            })?;
        if done && self.pos != ordinals.len() {
            return Err(Error::Conflict("archive content"));
        }
        Ok(done)
    }
}
