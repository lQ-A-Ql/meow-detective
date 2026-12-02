use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::SnapshotAnalysisReceipt;
use persistence_sqlite::repositories::evidence_lineage_repo::SnapshotExecutionEvidence;

use super::{preparation::LineagePreparation, LineagePublicationResult};
use crate::structure_runtime::NativeActivityResult;

pub(super) fn prepare(
    connection: &rusqlite::Connection,
    root: &Path,
    native: &NativeActivityResult,
    receipt: &SnapshotAnalysisReceipt,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let (kind, payload) = payload(native)?;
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
        NativeActivityResult::Derived(value) => super::native_mapping::prepare(
            prepared,
            &value.capture.source,
            &value.version,
            value
                .parents
                .iter()
                .map(|input| input.capture.source.clone())
                .collect(),
        )?,
        NativeActivityResult::Ceph(
            crate::structure_runtime::native_ceph::NativeCephResult::Rbd(value),
        ) => super::native_mapping::prepare(
            prepared,
            &value.capture.source,
            &value.version,
            value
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

pub(super) fn payload(
    native: &NativeActivityResult,
) -> LineagePublicationResult<(&'static str, serde_json::Value)> {
    Ok(match native {
        NativeActivityResult::Catalog(value) => ("catalog", serde_json::to_value(value)?),
        NativeActivityResult::PublishedCatalog(value) => {
            ("published_catalog", serde_json::to_value(value)?)
        }
        NativeActivityResult::Observation(value) => ("observation", serde_json::to_value(value)?),
        NativeActivityResult::Derived(value) => ("derived", serde_json::to_value(value)?),
        NativeActivityResult::Namespace(value) => ("namespace", serde_json::to_value(value)?),
        NativeActivityResult::Ceph(value) => ("ceph", serde_json::to_value(value)?),
        NativeActivityResult::UnlockedCatalog(value) => {
            ("unlocked_catalog", serde_json::to_value(value)?)
        }
    })
}
