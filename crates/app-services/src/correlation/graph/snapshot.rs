use super::super::{CorrelationError, MAX_CORRELATION_ARTIFACTS, MAX_CORRELATION_TIMELINE_ROWS};
use super::cache::{
    artifact_generation_key, get_cached_snapshot, resolve_case_id, store_cached_snapshot,
    CachedSnapshot,
};
use super::{
    append_rule_group, append_source_group, build_rule_groups, build_source_groups, empty_snapshot,
    finalize_snapshot_counts, merge_source_snapshot, persist_correlation_edges,
};
use crate::artifact_service::artifact_to_row;
use chrono::Utc;
use domain::analysis_query::{CorrelationEdge, CorrelationNode, CorrelationSnapshot};
use domain::{artifact_query::ArtifactRow, timeline::query::TimelineRow};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::SourceReadAccess;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub fn get_correlation_snapshot(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return compute_correlation_snapshot(conn);
    }
    let Some(case_id) = resolve_case_id(conn)? else {
        return compute_correlation_snapshot(conn);
    };
    let artifact_hash = artifact_generation_key(conn)?;
    if let Some(cached) = get_cached_snapshot(conn, &case_id)? {
        if cached.artifact_hash == artifact_hash {
            return deserialize_cached(&cached);
        }
    }
    compute_and_store(conn, &case_id, &artifact_hash, load_artifacts(conn)?)
}

pub fn get_correlation_snapshot_read_only(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return compute_correlation_snapshot_read_only(conn);
    }
    if let Some(case_id) = resolve_case_id(conn)? {
        let artifact_hash = artifact_generation_key(conn)?;
        if let Some(cached) = get_cached_snapshot(conn, &case_id)? {
            if cached.artifact_hash == artifact_hash {
                return deserialize_cached(&cached);
            }
        }
    }
    compute_correlation_snapshot_read_only(conn)
}

fn prepare_case_correlation(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    cancel_token: &AtomicBool,
) -> Result<(), CorrelationError> {
    for (source_id, source_conn) in
        source_kernel::source_db::open_ready_source_connections(case_conn, case_root, case_id)?
    {
        ensure_not_cancelled(cancel_token)?;
        let binding = super::read_binding::CorrelationReadBinding::capture(
            case_conn,
            case_id,
            &source_id,
            &source_conn,
        )?;
        let mut snapshot = get_correlation_snapshot(&source_conn)?;
        binding.finish(case_conn, &source_conn, &mut snapshot)?;
    }
    Ok(())
}

pub fn get_correlation_snapshot_read_only_for_case(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
) -> Result<CorrelationSnapshot, CorrelationError> {
    use crate::case_projection_service::publication::visibility;
    source_kernel::source_db::ready_data_sources(case_conn, case_id)?;
    let publication = visibility(case_conn, case_root, &case_id.0)?.require_readable()?;
    let sources = source_kernel::source_db::open_ready_source_connections_read_only(
        case_conn, case_root, case_id,
    )?;
    let mut merged = empty_snapshot();
    for (source_id, source_conn) in sources {
        let binding = super::read_binding::CorrelationReadBinding::capture(
            case_conn,
            case_id,
            &source_id,
            &source_conn,
        )?;
        let mut snapshot = get_correlation_snapshot_read_only(&source_conn)?;
        binding.finish(case_conn, &source_conn, &mut snapshot)?;
        merge_source_snapshot(&mut merged, snapshot, &source_id);
    }
    finalize_snapshot_counts(&mut merged);
    publication.require_same(visibility(case_conn, case_root, &case_id.0)?)?;
    Ok(merged)
}

pub(crate) fn rebuild_correlation_snapshot_for_case(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    cancel_token: &AtomicBool,
) -> Result<(), CorrelationError> {
    ensure_not_cancelled(cancel_token)?;
    prepare_case_correlation(case_conn, case_root, case_id, cancel_token)?;
    ensure_not_cancelled(cancel_token)
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<(), CorrelationError> {
    if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        Err(CorrelationError::Cancelled)
    } else {
        Ok(())
    }
}

fn compute_and_store(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    case_id: &str,
    artifact_hash: &str,
    artifacts: Vec<ArtifactRow>,
) -> Result<CorrelationSnapshot, CorrelationError> {
    let snapshot = build_snapshot_from(conn, &artifacts, &load_timelines(conn)?)?;
    store_cached_snapshot(conn, case_id, &snapshot, artifact_hash)?;
    Ok(snapshot)
}

fn deserialize_cached(cached: &CachedSnapshot) -> Result<CorrelationSnapshot, CorrelationError> {
    let mut snapshot =
        serde_json::from_str::<CorrelationSnapshot>(&cached.snapshot_json).map_err(|error| {
            CorrelationError::Other(format!("deserialize cached snapshot: {error}"))
        })?;
    snapshot.generated_at = Utc::now().to_rfc3339();
    Ok(snapshot)
}

fn compute_correlation_snapshot(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    let artifacts = load_artifacts(conn)?;
    let timelines = load_timelines(conn)?;
    build_snapshot_from(conn, &artifacts, &timelines)
}

fn compute_correlation_snapshot_read_only(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    let artifacts = load_artifacts(conn)?;
    let timelines = load_timelines(conn)?;
    build_snapshot_from_read_only(conn, &artifacts, &timelines)
}

/// Load at most [`MAX_CORRELATION_ARTIFACTS`] artifacts straight from the
/// created-order index (`created_at DESC, id ASC`), newest first, instead of
/// materializing every artifact DTO and truncating afterwards.
fn load_artifacts(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Vec<ArtifactRow>, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return Ok(Vec::new());
    }
    let rows = ArtifactRepo::new(conn)
        .list_by_family_after(None, None, MAX_CORRELATION_ARTIFACTS as u32)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|row| artifact_to_row(&row.artifact))
        .collect())
}

fn load_timelines(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Vec<TimelineRow>, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return Ok(Vec::new());
    }
    crate::timeline_service::query_timeline(conn, 0, MAX_CORRELATION_TIMELINE_ROWS)
        .map_err(|error| CorrelationError::Other(error.to_string()))
        .map(|page| {
            page.items
                .into_iter()
                .filter(|row| !row.source_object_id.trim().is_empty())
                .collect()
        })
}

fn build_snapshot_from(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    artifacts: &[ArtifactRow],
    timelines: &[TimelineRow],
) -> Result<CorrelationSnapshot, CorrelationError> {
    let source_groups = build_source_groups(conn, artifacts, timelines)?;
    let rule_groups = build_rule_groups(conn, artifacts, timelines)?;
    let mut snapshot = empty_snapshot();
    append_groups(&mut snapshot, source_groups, rule_groups);
    super::ordering::finalize_local_snapshot(&mut snapshot);
    let _ = persist_correlation_edges(conn, &snapshot.leads);
    Ok(snapshot)
}

fn build_snapshot_from_read_only(
    conn: &(impl SourceReadAccess + ?Sized),
    artifacts: &[ArtifactRow],
    timelines: &[TimelineRow],
) -> Result<CorrelationSnapshot, CorrelationError> {
    let source_groups = build_source_groups(conn, artifacts, timelines)?;
    let rule_groups = build_rule_groups(conn, artifacts, timelines)?;
    let mut snapshot = empty_snapshot();
    append_groups(&mut snapshot, source_groups, rule_groups);
    super::ordering::finalize_local_snapshot(&mut snapshot);
    Ok(snapshot)
}

fn append_groups(
    snapshot: &mut CorrelationSnapshot,
    source_groups: Vec<super::super::CorrelationSourceGroup>,
    rule_groups: Vec<super::super::CorrelationRuleGroup>,
) {
    let mut node_map = take_node_map(snapshot);
    let mut edge_map = take_edge_map(snapshot);
    for group in source_groups {
        append_source_group(
            &group,
            &mut node_map,
            &mut edge_map,
            &mut snapshot.clusters,
            &mut snapshot.leads,
        );
    }
    for group in rule_groups {
        append_rule_group(
            &group,
            &mut node_map,
            &mut edge_map,
            &mut snapshot.clusters,
            &mut snapshot.leads,
        );
    }
    snapshot.nodes = node_map.into_values().collect();
    snapshot.edges = edge_map.into_values().collect();
}

fn take_node_map(snapshot: &mut CorrelationSnapshot) -> BTreeMap<String, CorrelationNode> {
    snapshot
        .nodes
        .drain(..)
        .map(|node| (node.id.clone(), node))
        .collect()
}

fn take_edge_map(snapshot: &mut CorrelationSnapshot) -> BTreeMap<String, CorrelationEdge> {
    snapshot
        .edges
        .drain(..)
        .map(|edge| (edge.id.clone(), edge))
        .collect()
}
