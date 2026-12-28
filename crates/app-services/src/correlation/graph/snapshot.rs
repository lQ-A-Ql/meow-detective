use super::super::{CorrelationError, MAX_CORRELATION_ARTIFACTS, MAX_CORRELATION_TIMELINE_ROWS};
use super::cache::{lookup, store_cached_snapshot, SnapshotLookup};
use super::{
    append_rule_group, append_source_group, build_rule_groups, build_source_groups, empty_snapshot,
    finalize_snapshot_counts, merge_source_snapshot, persist_correlation_edges,
};
use crate::artifact_service::artifact_to_row;
use domain::analysis_query::CorrelationSnapshot;
use domain::{artifact_query::ArtifactRow, timeline::query::TimelineRow};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::SourceReadAccess;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub fn get_correlation_snapshot(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    match lookup(conn)? {
        SnapshotLookup::Cached(snapshot) => Ok(snapshot),
        SnapshotLookup::Unbound => compute_correlation_snapshot(conn),
        SnapshotLookup::Missing {
            case_id,
            artifact_hash,
        } => {
            let snapshot = compute_correlation_snapshot(conn)?;
            let _ = persist_correlation_edges(conn, &case_id, &snapshot.leads);
            store_cached_snapshot(conn, &case_id, &snapshot, &artifact_hash)?;
            Ok(snapshot)
        }
    }
}

pub fn get_correlation_snapshot_read_only(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    match lookup(conn)? {
        SnapshotLookup::Cached(snapshot) => Ok(snapshot),
        SnapshotLookup::Unbound | SnapshotLookup::Missing { .. } => {
            compute_correlation_snapshot(conn)
        }
    }
}

fn prepare_case_correlation(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    cancel_token: &AtomicBool,
) -> Result<(), CorrelationError> {
    let sources = source_kernel::source_db::ready_data_sources(case_conn, case_id)?;
    // A later source may have an invalid schema or a missing catalog. Validate
    // the entire set before the first cache mutation, one writer at a time.
    for (source, _) in &sources {
        ensure_not_cancelled(cancel_token)?;
        source_kernel::source_db::open_ready_source_by_id(
            case_conn, case_root, case_id, &source.id,
        )?;
    }
    for (source, storage) in sources {
        ensure_not_cancelled(cancel_token)?;
        let source_id = source.id;
        let current = persistence_sqlite::repositories::DataSourceRepo::new(case_conn)
            .find_by_id_with_storage(case_id, &source_id)?;
        if !current.is_some_and(|(_, current)| current == storage) {
            return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
        }
        let source_conn = source_kernel::source_db::open_ready_source_by_id(
            case_conn, case_root, case_id, &source_id,
        )?
        .connection;
        ensure_not_cancelled(cancel_token)?;
        let binding = super::read_binding::CorrelationReadBinding::capture(
            case_conn,
            case_id,
            &source_id,
            &source_conn,
        )?;
        ensure_not_cancelled(cancel_token)?;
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
    let snapshot = read_case_sources(
        case_conn,
        case_root,
        case_id,
        empty_snapshot(),
        merge_source_snapshot,
        |mut merged| {
            finalize_snapshot_counts(&mut merged);
            merged
        },
    )?;
    publication.require_same(visibility(case_conn, case_root, &case_id.0)?)?;
    Ok(snapshot)
}

pub(super) fn read_case_sources<T, R>(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    mut state: T,
    mut append: impl FnMut(&mut T, CorrelationSnapshot, &domain::DataSourceId),
    finish: impl FnOnce(T) -> R,
) -> Result<R, CorrelationError> {
    for source in source_kernel::source_db::ready_source_reads(case_conn, case_root, case_id)? {
        let (source_id, source_conn) = source?;
        let binding = super::read_binding::CorrelationReadBinding::capture(
            case_conn,
            case_id,
            &source_id,
            &source_conn,
        )?;
        let mut snapshot = get_correlation_snapshot_read_only(&source_conn)?;
        binding.finish(case_conn, &source_conn, &mut snapshot)?;
        append(&mut state, snapshot, &source_id);
    }
    Ok(finish(state))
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

fn compute_correlation_snapshot(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<CorrelationSnapshot, CorrelationError> {
    let artifacts = load_artifacts(conn)?;
    let timelines = load_timelines(conn)?;
    let source_groups = build_source_groups(conn, &artifacts, &timelines)?;
    let rule_groups = build_rule_groups(conn, &artifacts, &timelines)?;
    let mut snapshot = empty_snapshot();
    let mut node_map = BTreeMap::new();
    let mut edge_map = BTreeMap::new();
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
    super::ordering::finalize_local_snapshot(&mut snapshot);
    Ok(snapshot)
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
