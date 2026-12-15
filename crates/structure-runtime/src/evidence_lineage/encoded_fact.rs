use serde_json::value::{to_raw_value, RawValue};

use super::{pages::PreparedFact, LineagePublicationResult};

/// Private owner binding an immutable lineage fact to its single Serde JSON encoding.
///
/// There is intentionally no constructor accepting arbitrary `(fact, bytes)` pairs:
/// callers must pass an actual `SealedLineageFact` through [`Self::encode`] so
/// membership verification and page serialization always observe the exact same fact.
pub(super) struct EncodedLineageFact {
    fact: PreparedFact,
    raw: Box<RawValue>,
}

impl EncodedLineageFact {
    pub(super) fn encode(fact: PreparedFact) -> LineagePublicationResult<Self> {
        let raw = to_raw_value(&fact)?;
        Ok(Self { fact, raw })
    }

    pub(super) fn fact(&self) -> &PreparedFact {
        &self.fact
    }

    pub(super) fn byte_len(&self) -> u64 {
        self.raw.get().len() as u64
    }

    pub(super) fn into_raw(self) -> Box<RawValue> {
        self.raw
    }
}
