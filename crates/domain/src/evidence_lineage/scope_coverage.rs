use crate::structure::{canonical_identity_digest, ByteRangeSet, TargetCoverage};

use super::{EvidenceLineageError, EvidenceScope};

impl EvidenceScope {
    pub fn for_coverage(coverage: &TargetCoverage) -> Result<Self, EvidenceLineageError> {
        coverage.validate()?;
        match coverage {
            TargetCoverage::Unresolved(_) => Err(EvidenceLineageError::VerificationScopeMismatch),
            TargetCoverage::Bytes(bytes) => {
                let ranges = if bytes.target_size == 0 && bytes.requested.is_empty() {
                    ByteRangeSet::full(0)?
                } else {
                    ByteRangeSet::new(bytes.target_size, bytes.requested.clone())?
                };
                Self::bytes(ranges)
            }
            TargetCoverage::Namespace(namespace) => Self::namespace(
                namespace.context.native_namespace.clone(),
                canonical_identity_digest(
                    "evidence-namespace-selector-v1",
                    &(
                        &namespace.context,
                        &namespace.root_id,
                        &namespace.query_sha256,
                        &namespace.ordering_id,
                    ),
                )?,
            ),
            TargetCoverage::Keys(keys) => Self::keys(
                keys.context.native_namespace.clone(),
                canonical_identity_digest(
                    "evidence-key-selector-v1",
                    &(&keys.context, &keys.ordering, &keys.requested),
                )?,
            ),
            TargetCoverage::Events(events) => Self::events(
                events.context.native_namespace.clone(),
                canonical_identity_digest(
                    "evidence-event-selector-v1",
                    &(
                        &events.context,
                        &events.sequence_domain,
                        &events.native_ordering_id,
                        &events.ordering,
                        &events.requested,
                        &events.event_clock,
                        &events.observation_clock,
                        &events.receipt_clock,
                    ),
                )?,
            ),
            TargetCoverage::Runtime(runtime) => Self::runtime(
                runtime.context.native_namespace.clone(),
                canonical_identity_digest(
                    "evidence-runtime-selector-v1",
                    &(&runtime.context, &runtime.snapshot_id, &runtime.requested),
                )?,
            ),
        }
    }
}
