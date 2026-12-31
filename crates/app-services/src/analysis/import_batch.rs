use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::{
    analysis_query::{ImportBatchListItemDto, ImportBatchSummaryDto},
    CaseId,
};
use persistence_sqlite::{
    repositories::{DataSourceRepo, LinuxImportSetRepo, SourceRevisionRepo},
    CaseReadAccess,
};
use source_reconstruction::cluster_service::{read_manifest_summary, ClusterServiceError, Result};

pub fn list_import_batches(
    conn: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
) -> Result<Vec<ImportBatchListItemDto>> {
    Ok(LinuxImportSetRepo::new(conn).list_batches(&case.0)?)
}

pub fn get_import_batch_summary(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case: &CaseId,
    batch_id: &str,
) -> Result<ImportBatchSummaryDto> {
    let batches = LinuxImportSetRepo::new(conn);
    let batch = batches
        .batch(&case.0, batch_id)?
        .ok_or(ClusterServiceError::InvalidClusterId)?;
    let registered = DataSourceRepo::new(conn)
        .find_by_case_with_storage(case)?
        .into_iter()
        .map(|(source, storage)| {
            (
                source.id.0,
                (source.provenance.hash_status, storage.import_state),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut sources = batches
        .find_members(batch_id)?
        .into_iter()
        .filter_map(|member| member.data_source_id)
        .filter(|id| registered.contains_key(id))
        .collect::<BTreeSet<_>>();
    let mut diagnostics = Vec::new();
    if batch.state != "ready" {
        diagnostics.push(format!("import batch state is {}", batch.state));
    }
    if sources.len() != batch.member_count as usize
        || sources
            .iter()
            .any(|id| registered[id].0 != domain::DataSourceHashStatus::Hashed)
    {
        diagnostics.push("one or more members lack completed source hash verification".into());
    }
    let manifest_digest = match read_manifest_summary(root, batch_id) {
        Ok(manifest) => {
            diagnostics.extend(manifest.diagnostics);
            Some(manifest.manifest_digest)
        }
        Err(_) => {
            diagnostics.push("import batch manifest is missing or invalid".into());
            None
        }
    };
    let mut remaining = BTreeMap::<String, usize>::new();
    let mut children = BTreeMap::<String, Vec<String>>::new();
    for input in SourceRevisionRepo::new(conn).derivation_parents(&case.0)? {
        *remaining
            .entry(input.derived_source_id.clone())
            .or_default() += 1;
        children
            .entry(input.parent_source_id)
            .or_default()
            .push(input.derived_source_id);
    }
    let mut ready = false;
    let mut pending = sources.iter().cloned().collect::<VecDeque<_>>();
    while let Some(id) = pending.pop_front() {
        for child in children.remove(&id).unwrap_or_default() {
            let count = remaining.get_mut(&child).expect("indexed derived source");
            *count -= 1;
            if *count == 0 && registered.contains_key(&child) && sources.insert(child.clone()) {
                ready |= registered[&child].1 == "ready";
                pending.push_back(child);
            }
        }
    }
    let capability_level = if ready {
        "bounded_preview"
    } else if batch.ready_count > 0 {
        "metadata_only"
    } else {
        "unsupported"
    };
    Ok(ImportBatchSummaryDto {
        batch_id: batch.batch_id,
        capability_level: capability_level.into(),
        manifest_digest,
        source_ids: sources.into_iter().collect(),
        diagnostics,
    })
}
