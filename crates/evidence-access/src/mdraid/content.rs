use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::DataSourceKind;

use super::{MdRaidArrayPlan, MdRaidMemberOrigin, MdRaidPlanError};
use crate::source_runtime::content::{ContentError, SnapshotReader};

pub fn mdraid_reader_content_bytes(plan: &MdRaidArrayPlan) -> u64 {
    let manifest = plan
        .source_content
        .iter()
        .map(|content| content.snapshot.metadata_bytes() + content.source_path.len() as u64)
        .sum::<u64>();
    plan.members
        .iter()
        .map(|member| {
            let count = match &member.origin {
                MdRaidMemberOrigin::Direct { .. } => 1,
                MdRaidMemberOrigin::Lvm { identity, .. } => identity.pv_sources.len(),
            };
            (1024 * 1024 + manifest).saturating_mul(count as u64)
        })
        .sum()
}

pub(super) fn input_sources(
    plan: &MdRaidArrayPlan,
) -> Result<BTreeMap<String, DataSourceKind>, MdRaidPlanError> {
    let mut sources = BTreeMap::new();
    for member in &plan.members {
        let inputs = match &member.origin {
            MdRaidMemberOrigin::Direct {
                source_path,
                source_kind,
                ..
            } => {
                vec![(source_path.as_str(), source_kind)]
            }
            MdRaidMemberOrigin::Lvm { identity, .. } => identity
                .pv_sources
                .iter()
                .map(|source| {
                    Ok((
                        source.source_path.as_str(),
                        source
                            .source_kind
                            .as_ref()
                            .ok_or(MdRaidPlanError::InvalidContentIdentity)?,
                    ))
                })
                .collect::<Result<Vec<_>, MdRaidPlanError>>()?,
        };
        for (path, kind) in inputs {
            let path = std::fs::canonicalize(path)?.to_string_lossy().into_owned();
            if sources
                .insert(path, kind.clone())
                .is_some_and(|known| known != *kind)
            {
                return Err(MdRaidPlanError::InvalidContentIdentity);
            }
        }
    }
    Ok(sources)
}

pub(super) fn validate_content_bindings(plan: &MdRaidArrayPlan) -> Result<(), MdRaidPlanError> {
    let inputs = input_sources(plan)?;
    if inputs.len() != plan.source_content.len() || inputs.is_empty() {
        return Err(MdRaidPlanError::InvalidContentIdentity);
    }
    for ((path, kind), content) in inputs.iter().zip(&plan.source_content) {
        if path != &content.source_path || kind != &content.source_kind {
            return Err(MdRaidPlanError::InvalidContentIdentity);
        }
        content.validate().map_err(map_content_error)?;
    }
    Ok(())
}

pub(super) fn open_verified_source(
    plan: &MdRaidArrayPlan,
    path: &Path,
    kind: &DataSourceKind,
    cancel: &AtomicBool,
) -> Result<Box<dyn evidence_core::EvidenceReader>, MdRaidPlanError> {
    super::check_cancel(cancel)?;
    let canonical = path.canonicalize()?.to_string_lossy().into_owned();
    let identity = plan
        .source_content
        .iter()
        .find(|content| content.source_path == canonical && content.source_kind == *kind)
        .ok_or(MdRaidPlanError::InvalidContentIdentity)?;
    let factory = crate::source_runtime::open_factory_with_cancel(path, kind, cancel)?;
    let source = factory.open_reader_with_cancel(cancel)?;
    super::check_cancel(cancel)?;
    Ok(Box::new(SnapshotReader::new(
        source,
        Arc::new(identity.clone()),
    )?))
}

fn map_content_error(error: ContentError) -> MdRaidPlanError {
    match error {
        ContentError::Cancelled => MdRaidPlanError::Cancelled,
        ContentError::Changed => MdRaidPlanError::SourceContentChanged,
        ContentError::InvalidIdentity => MdRaidPlanError::InvalidContentIdentity,
        ContentError::Io(error) => error.into(),
    }
}
