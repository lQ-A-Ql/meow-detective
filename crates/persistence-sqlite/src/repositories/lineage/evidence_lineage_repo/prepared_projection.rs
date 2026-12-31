use std::ops::Range;

use domain::evidence_lineage::{
    AssertionSemanticVersion, ExecutionEvidenceLink, LineageRelationKind,
};

use super::{
    projection_execution::ExecutionBinding,
    storage,
    support::{prepare_support_entries, PreparedSupportGroup, PreparedSupportLink},
    LineageRepoError, LineageRepoResult, SealedLineageCursor, SealedLineageFact,
    VerifiedLineagePage,
};

/// Opaque pre-computed version, support-identity, and execution-link payload for
/// one fact in a sealed lineage page.
pub struct PreparedProjectionItem {
    pub(super) version: AssertionSemanticVersion,
    pub(super) relation: LineageRelationKind,
    pub(super) relation_tag: String,
    pub(super) version_json: String,
    pub(super) assertion_ref_id: String,
    pub(super) support_groups: Vec<PreparedSupportGroup>,
    pub(super) support_links: Vec<PreparedSupportLink>,
    pub(super) link: ExecutionEvidenceLink,
    pub(super) link_json: String,
    encoded_bytes: usize,
}

impl PreparedProjectionItem {
    fn prepare(binding: &ExecutionBinding, fact: &SealedLineageFact) -> LineageRepoResult<Self> {
        let version = fact.version.clone();
        let relation = fact.relation;
        let version_json = storage::encode(&version)?;
        let relation_tag = storage::tag(&relation)?;
        let (support_groups, support_links) = prepare_support_entries(&version, relation)?;
        let link = binding.execution_link(fact)?;
        let link_json = storage::encode(&link)?;
        let assertion_ref_id = link.subject().canonical_id()?;
        let encoded_bytes = Self::compute_encoded_bytes(
            &version_json,
            &relation_tag,
            &assertion_ref_id,
            &link_json,
            &support_groups,
            &support_links,
        )?;
        Ok(Self {
            version,
            relation,
            relation_tag,
            version_json,
            assertion_ref_id,
            support_groups,
            support_links,
            link,
            link_json,
            encoded_bytes,
        })
    }

    fn compute_encoded_bytes(
        version_json: &str,
        relation_tag: &str,
        assertion_ref_id: &str,
        link_json: &str,
        groups: &[PreparedSupportGroup],
        links: &[PreparedSupportLink],
    ) -> LineageRepoResult<usize> {
        let mut total = version_json
            .len()
            .checked_add(relation_tag.len())
            .and_then(|n| n.checked_add(assertion_ref_id.len()))
            .and_then(|n| n.checked_add(link_json.len()))
            .ok_or(LineageRepoError::Limit("prepared projection batch bytes"))?;
        for group in groups {
            total = total
                .checked_add(group.encoded_bytes())
                .ok_or(LineageRepoError::Limit("prepared projection batch bytes"))?;
        }
        for link in links {
            total = total
                .checked_add(link.encoded_bytes())
                .ok_or(LineageRepoError::Limit("prepared projection batch bytes"))?;
        }
        Ok(total)
    }

    pub(super) fn encoded_bytes(&self) -> usize {
        self.encoded_bytes
    }
}

/// Bounded group of pre-computed projection items derived exclusively from a
/// `VerifiedLineagePage` and an immutable `ExecutionBinding`.
pub struct PreparedProjectionBatch {
    binding: ExecutionBinding,
    cursor: SealedLineageCursor,
    range: Range<usize>,
    items: Vec<PreparedProjectionItem>,
    encoded_bytes: usize,
}

impl PreparedProjectionBatch {
    /// Prepares facts in publication order (`facts.iter().rev()`) over `range`,
    /// delegating pure per-item computation to `run` (e.g. `record_batch`).
    pub fn prepare_with<E, F>(
        verified: &VerifiedLineagePage,
        binding: &ExecutionBinding,
        range: Range<usize>,
        max_bytes: usize,
        run: F,
    ) -> Result<Self, E>
    where
        E: From<LineageRepoError>,
        F: FnOnce(
            Vec<&SealedLineageFact>,
            &(dyn Fn(&SealedLineageFact) -> LineageRepoResult<PreparedProjectionItem> + Sync),
        ) -> Result<Vec<PreparedProjectionItem>, E>,
    {
        let facts = &verified.page().facts;
        if max_bytes == 0 || range.is_empty() || range.end > facts.len() {
            return Err(LineageRepoError::Binding("prepared projection batch range").into());
        }
        let slice = range
            .clone()
            .map(|position| &facts[facts.len() - 1 - position])
            .collect::<Vec<_>>();
        let expected_len = slice.len();
        let prepare_item =
            |fact: &SealedLineageFact| PreparedProjectionItem::prepare(binding, fact);
        let items = run(slice, &prepare_item)?;
        if items.len() != expected_len {
            return Err(LineageRepoError::Binding("prepared projection batch count").into());
        }
        let encoded_bytes = items.iter().try_fold(0usize, |acc, item| {
            acc.checked_add(item.encoded_bytes())
                .ok_or(LineageRepoError::Limit("prepared projection batch bytes"))
        })?;
        if encoded_bytes > max_bytes {
            return Err(LineageRepoError::Limit("prepared projection batch bytes").into());
        }
        Ok(Self {
            binding: binding.clone(),
            cursor: verified.cursor().clone(),
            range,
            items,
            encoded_bytes,
        })
    }

    pub fn prepare_serial(
        verified: &VerifiedLineagePage,
        binding: &ExecutionBinding,
        range: Range<usize>,
        max_bytes: usize,
    ) -> LineageRepoResult<Self> {
        Self::prepare_with(verified, binding, range, max_bytes, |slice, encode| {
            slice.into_iter().map(encode).collect()
        })
    }

    pub fn cursor(&self) -> &SealedLineageCursor {
        &self.cursor
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn encoded_bytes(&self) -> usize {
        self.encoded_bytes
    }

    pub(super) fn binding(&self) -> &ExecutionBinding {
        &self.binding
    }

    pub(super) fn items(&self) -> &[PreparedProjectionItem] {
        &self.items
    }
}
