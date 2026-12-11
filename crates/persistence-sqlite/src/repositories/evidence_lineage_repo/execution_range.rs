use domain::evidence_lineage::{ExecutionEvidenceLink, VerificationKind};
use domain::structure::{
    ByteRangeSet, ReadVerification, TargetCoverage, TargetSelector, VerificationReceipt,
};

use super::execution_activity::{ExecutionActivity, RangeSource};
use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl EvidenceLineageRepo<'_> {
    pub(super) fn require_range_claim(
        &self,
        link: &ExecutionEvidenceLink,
        receipt: &VerificationReceipt,
        activity: &ExecutionActivity,
        source: Option<&RangeSource>,
    ) -> LineageRepoResult<()> {
        let Some(TargetSelector::Block { range, .. }) = activity.subject.target() else {
            return Err(LineageRepoError::Binding("range activity selector"));
        };
        let range = *range;
        let Some(TargetCoverage::Bytes(requested)) = &activity.requested_coverage else {
            return Err(LineageRepoError::Binding("range activity coverage"));
        };
        let resolved;
        let source = match source {
            Some(source) => source,
            None => {
                resolved = self.range_source(link, activity)?;
                &resolved
            }
        };
        let expected = ByteRangeSet::new(source.target_size, [range])
            .map_err(|_| LineageRepoError::Binding("range selector bounds"))?;
        let expected_coverage = if source.target_size == 0 {
            &[][..]
        } else {
            expected.ranges()
        };
        let claim = link.verification();
        if source.source != receipt.source_revision
            || requested.target_size != source.target_size
            || requested.requested != expected_coverage
            || receipt.ranges != expected
            || claim.scope().ranges() != Some(&receipt.ranges)
            || !matches!(
                (claim.kind(), receipt.verification),
                (
                    VerificationKind::ContentDigest,
                    ReadVerification::ContentDigest
                ) | (
                    VerificationKind::NativeChecksum,
                    ReadVerification::NativeChecksum
                ) | (VerificationKind::RangeCoverage, _)
            )
        {
            return Err(LineageRepoError::Binding(
                "range selector, source or receipt coverage",
            ));
        }
        if let Some(coverage) = claim.coverage() {
            let TargetCoverage::Bytes(coverage) = coverage else {
                return Err(LineageRepoError::Binding(
                    "range verification coverage kind",
                ));
            };
            if coverage.target_size != source.target_size
                || coverage.requested != expected_coverage
                || coverage.verified != expected_coverage
                || !coverage.native_holes.is_empty()
                || !coverage.unknown.is_empty()
                || !coverage.unreadable.is_empty()
            {
                return Err(LineageRepoError::Binding("range verification coverage"));
            }
        }
        Ok(())
    }
}
