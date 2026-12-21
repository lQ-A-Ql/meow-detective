use super::{Error, Result};
use sha2::{Digest, Sha256};

pub(super) type Hash = [u8; 32];

pub(super) fn leaf(manifest: &str, ordinal: u64, bytes: &[u8]) -> Hash {
    Sha256::new()
        .chain_update(b"meow.lineage.leaf.v1\0")
        .chain_update(manifest.as_bytes())
        .chain_update(ordinal.to_be_bytes())
        .chain_update((bytes.len() as u64).to_be_bytes())
        .chain_update(bytes)
        .finalize()
        .into()
}

pub(super) fn parent(left: &Hash, right: &Hash) -> Hash {
    Sha256::new()
        .chain_update(b"meow.lineage.node.v1\0")
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}

/// A pending subtree at level n covers 2^n consecutive records.
#[derive(Default)]
pub(super) struct Frontier {
    pending: Vec<Option<Hash>>,
    pub count: u64,
}

impl Frontier {
    pub fn append(
        &mut self,
        mut hash: Hash,
        mut emit: impl FnMut(u16, u64, Hash) -> Result<()>,
    ) -> Result<()> {
        let mut position = self.count;
        let mut level = 0usize;
        self.count = self
            .count
            .checked_add(1)
            .ok_or(Error::Limit("archive size"))?;
        loop {
            emit(level as u16, position, hash)?;
            if self.pending.len() == level {
                self.pending.push(Some(hash));
                break;
            }
            let Some(left) = self.pending[level].take() else {
                self.pending[level] = Some(hash);
                break;
            };
            hash = parent(&left, &hash);
            position /= 2;
            level += 1;
        }
        Ok(())
    }

    /// An unmatched right child is promoted without duplication.
    pub fn finish(&self, mut emit: impl FnMut(u16, u64, Hash) -> Result<()>) -> Result<Hash> {
        let mut right = None;
        for (level, hash) in self.pending.iter().enumerate() {
            if let Some(value) = right {
                emit(level as u16, (self.count - 1) >> level, value)?;
            }
            right = match (*hash, right) {
                (Some(left), Some(right)) => Some(parent(&left, &right)),
                (left, right) => left.or(right),
            };
        }
        right.ok_or(Error::Invalid("empty archive"))
    }
}
