use crate::lineage_archive::{family, storage_error, Index, Result};
use persistence_fjall::{encode_key, KeyPart};

pub(in crate::lineage_archive) struct ScopeKeyEncoder {
    record_prefix: Vec<u8>,
    node_prefix: Vec<u8>,
    index_prefixes: [Vec<u8>; 8],
}

fn index_slot(index: Index) -> usize {
    match index {
        Index::Version => 0,
        Index::Head => 1,
        Index::Reference => 2,
        Index::Execution => 3,
        Index::ByAssertion => 4,
        Index::ByInput => 5,
        Index::BySubject => 6,
        Index::AnalysisObject => 7,
    }
}

fn encode_prefix(name: &str, scope: &str) -> Result<Vec<u8>> {
    encode_key(name, &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)
}

impl ScopeKeyEncoder {
    pub(in crate::lineage_archive) fn new(scope: &str) -> Result<Self> {
        let index_prefixes = [
            encode_prefix(family(Index::Version), scope)?,
            encode_prefix(family(Index::Head), scope)?,
            encode_prefix(family(Index::Reference), scope)?,
            encode_prefix(family(Index::Execution), scope)?,
            encode_prefix(family(Index::ByAssertion), scope)?,
            encode_prefix(family(Index::ByInput), scope)?,
            encode_prefix(family(Index::BySubject), scope)?,
            encode_prefix(family(Index::AnalysisObject), scope)?,
        ];
        Ok(Self {
            record_prefix: encode_prefix("lineage.record.v1", scope)?,
            node_prefix: encode_prefix("lineage.merkle.v1", scope)?,
            index_prefixes,
        })
    }

    pub(in crate::lineage_archive) fn record_key(&self, ordinal: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.record_prefix.len() + 9);
        out.extend_from_slice(&self.record_prefix);
        out.push(0x13);
        out.extend_from_slice(&ordinal.to_be_bytes());
        out
    }

    pub(in crate::lineage_archive) fn node_key(&self, level: u16, position: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.node_prefix.len() + 12);
        out.extend_from_slice(&self.node_prefix);
        out.push(0x11);
        out.extend_from_slice(&level.to_be_bytes());
        out.push(0x13);
        out.extend_from_slice(&position.to_be_bytes());
        out
    }

    pub(in crate::lineage_archive) fn index_key(
        &self,
        index: Index,
        id: &str,
        ordinal: u64,
    ) -> Result<Vec<u8>> {
        let len = u32::try_from(id.len()).map_err(|_| {
            storage_error(persistence_fjall::FjallStorageError::KeyPartTooLarge {
                length: id.len(),
            })
        })?;
        let prefix = &self.index_prefixes[index_slot(index)];
        let mut out = Vec::with_capacity(prefix.len() + 5 + id.len() + 9);
        out.extend_from_slice(prefix);
        out.push(0x01);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(id.as_bytes());
        out.push(0x13);
        out.extend_from_slice(&ordinal.to_be_bytes());
        Ok(out)
    }
}
