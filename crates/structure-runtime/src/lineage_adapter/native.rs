use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::SnapshotAnalysisReceipt;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{preparation::LineagePreparation, LineagePublicationResult};
use crate::structure_runtime::NativeActivityResult;

pub(super) fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    native: &NativeActivityResult,
    receipt: &SnapshotAnalysisReceipt,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let kind = native.kind();
    let payload = native.payload()?;
    let mut evidence = SnapshotExecutionEvidence::native(receipt, kind, &payload)?;
    match native {
        NativeActivityResult::Namespace(value) => {
            super::namespace::prepare(root, value, cancel, prepared, &mut evidence)?
        }
        NativeActivityResult::Observation(value) => {
            super::source_metadata::prepare(
                connection,
                &value.capture.source,
                kind,
                &receipt.output_sha256,
                prepared,
            )?;
            super::native_observations::prepare(value, prepared)?
        }
        NativeActivityResult::Derived(value) => {
            super::native_mapping::prepare(
                prepared,
                &value.capture.source,
                &value.version,
                value
                    .plan
                    .parents
                    .iter()
                    .map(|input| input.capture.source.clone())
                    .collect(),
            )?;
            super::native_members::prepare(value, &evidence, prepared)?;
        }
        NativeActivityResult::Ceph(
            crate::structure_runtime::native_ceph::NativeCephResult::Rbd(value),
        ) => super::native_mapping::prepare(
            prepared,
            &value.capture.source,
            &value.version,
            value
                .plan
                .inputs
                .iter()
                .map(|input| input.capture.source.clone())
                .collect(),
        )?,
        _ => super::source_metadata::prepare(
            connection,
            &native.source_capture().source,
            kind,
            &receipt.output_sha256,
            prepared,
        )?,
    }
    evidence.finish()?;
    prepared.snapshot = Some(evidence);
    Ok(())
}
