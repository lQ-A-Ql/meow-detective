use domain::evidence_lineage::EvidenceRef;
use persistence_sqlite::repositories::{ArchivedOutputAssertion, MAX_LINEAGE_PAGE_BYTES};

use super::{Error, Result};

pub(in crate::lineage_archive) const EXPANSION_LIMIT: &str = "archive expanded history bytes";

pub(in crate::lineage_archive) fn charge(bytes: &mut usize, cost: usize) -> Result<()> {
    *bytes = bytes.saturating_add(cost);
    if *bytes > MAX_LINEAGE_PAGE_BYTES as usize {
        return Err(Error::Limit(EXPANSION_LIMIT));
    }
    Ok(())
}

pub(in crate::lineage_archive) fn reference(value: &EvidenceRef) -> usize {
    let mut bytes =
        size_of::<EvidenceRef>() + value.case_id().len() + value.canonical_id_str().len();
    if let Some(id) = value.local_id() {
        bytes += id.len();
    }
    if let Some(source) = value.source() {
        bytes += source.source_id.len();
    }
    if let Some(generation) = value.generation() {
        bytes += generation.generation().len();
    }
    if let Some(id) = value.assertion_identity() {
        bytes += id.logical_key().len() + id.version_id().len();
    }
    if let Some(version) = value.object_version_id() {
        bytes += version.0.len();
    }
    bytes
}

pub(in crate::lineage_archive) fn output(value: &ArchivedOutputAssertion) -> usize {
    size_of::<ArchivedOutputAssertion>() - 2 * size_of::<EvidenceRef>()
        + reference(&value.subject)
        + reference(&value.assertion)
        + value.fixed_inputs.iter().map(reference).sum::<usize>()
}
