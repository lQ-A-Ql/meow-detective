use std::{rc::Rc, sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::SourceReadSnapshot;

use super::super::{
    history::HistoryKeys, reader::prepared_lookup::filters, reader::scratch::check_cancel,
    scan::IndexVerification, Index,
};
use super::{ArchiveWriter, Error, Result};

pub(super) struct Sealing {
    root: String,
    snapshot: SourceReadSnapshot,
    epoch: u64,
    scan: IndexVerification,
    filter: Option<HistoryKeys>,
    digest: Option<String>,
}

impl Sealing {
    pub(super) fn finish(self) -> Result<(String, String, u64, Option<Rc<HistoryKeys>>)> {
        let digest = self
            .digest
            .ok_or(Error::Binding("incomplete archive indexes"))?;
        Ok((self.root, digest, self.epoch, self.filter.map(Rc::new)))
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
            let (epoch, snapshot) = self.store.database().read_meta_snapshot();
            self.sealing = Some(Sealing {
                root: hex::encode(root),
                snapshot,
                epoch,
                scan: IndexVerification::default(),
                filter: filters::reserve(self.tree.count, 0),
                digest: None,
            });
        }
        let progress = self.sealing.as_mut().expect("started sealing");
        let is_namespace = self.kind == "namespace";
        if progress.digest.is_none() {
            progress.digest = progress.scan.advance_digest_with(
                &progress.snapshot,
                &self.scope,
                self.tree.count,
                until,
                &|| check_cancel(cancel),
                |index, id, _| {
                    if is_namespace && index == Index::BySubject {
                        return Ok(());
                    }
                    if let Some(filter) = &mut progress.filter {
                        if matches!(
                            index,
                            Index::Version | Index::Head | Index::Reference | Index::BySubject
                        ) {
                            filter.remember(index, id);
                        }
                    }
                    Ok(())
                },
            )?;
        }
        Ok(progress.digest.is_some())
    }
}
