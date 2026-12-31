use domain::evidence_lineage::{ExecutionEvidenceLink, VerificationKind};
use domain::structure::{
    ByteRangeSet, ReadVerification, TargetCoverage, TargetSelector, VerificationReceipt,
};

use super::execution_activity::ExecutionActivity;
use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn require_range_claim(
        &self,
        link: &ExecutionEvidenceLink,
        receipt: &VerificationReceipt,
        activity: &ExecutionActivity,
    ) -> LineageRepoResult<()> {
        let Some(TargetSelector::Block { range, .. }) = activity.subject.target() else {
            return Err(LineageRepoError::Binding("range activity selector"));
        };
        let range = *range;
        let Some(TargetCoverage::Bytes(requested)) = &activity.requested_coverage else {
            return Err(LineageRepoError::Binding("range activity coverage"));
        };
        let source = activity
            .range_source
            .as_ref()
            .ok_or(LineageRepoError::Binding("range activity source"))?;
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
