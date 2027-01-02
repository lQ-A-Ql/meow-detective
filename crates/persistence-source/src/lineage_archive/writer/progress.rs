use std::{sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::SourceReadSnapshot;

use super::super::{reader::scratch::check_cancel, scan::IndexScan};
use super::{ArchiveWriter, Error, Result};

pub(super) struct Sealing {
    root: String,
    snapshot: SourceReadSnapshot,
    scan: IndexScan,
    complete: bool,
}

impl Sealing {
    pub(super) fn finish(self) -> Result<(String, String)> {
        if !self.complete {
            return Err(Error::Binding("incomplete archive indexes"));
        }
        Ok((self.root, self.scan.finish()))
    }
}

impl ArchiveWriter {
    /// Validate a private archive before comparing any replayed record with it.
    pub fn advance_recovery(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let Some(prepared) = self.prepared.as_mut() else {
            return Ok(true);
        };
        match prepared.advance(cancel, until) {
            Err(Error::Conflict(_) | Error::Invalid(_) | Error::NotFound(_)) => {
                // No input has been consumed. A damaged private archive can be rebuilt.
                self.rebuild_verified_prefix()?;
                Ok(true)
            }
            result => result,
        }
    }

    /// Finish the record tree once and resume index hashing on the same snapshot.
    pub fn advance_seal(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        check_cancel(cancel)?;
        if let Some(prepared) = &self.prepared {
            return Ok(prepared.verified());
        }
        if self.sealing.is_none() {
            let root = self.tree.finish(|level, position, value| {
                self.buffer.put(
                    &self.store,
                    self.keys.node_key(level, position),
                    value.to_vec(),
                )
            })?;
            self.buffer.flush(&self.store)?;
            self.sealing = Some(Sealing {
                root: hex::encode(root),
                snapshot: self.store.database().read_snapshot(),
                scan: IndexScan::new(),
                complete: false,
            });
        }
        let progress = self.sealing.as_mut().expect("started sealing");
        if !progress.complete {
            progress.complete =
                progress
                    .scan
                    .advance(&progress.snapshot, &self.scope, until, |_, _, _| {
                        check_cancel(cancel)
                    })?;
        }
        Ok(progress.complete)
    }
}
