use super::progress::{TimelineProgressCallback, TimelineWork};
use super::projection_work::ProjectionWork;
use super::{
    TimelineProjectionError, TimelineProjectionStats, TimelineWriteTimings, FILE_PROJECTION_KEY,
    GRAPH_PROJECTION_KEY,
};
use domain::DataSourcePlatform;
use persistence_source::repositories::TimelineProjectionRepo;
use persistence_source::store as generation;
use persistence_source::store as meta;
use persistence_source::store::WriteDurability;
use persistence_source::store::{
    CatalogRecordStore, ScanDirection, SegmentedReplaceOutcome, TimelineRecord, TimelineRecordStore,
};
use persistence_source::{SourceReadAccess, SourceWriteSession};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

pub(super) fn identity(
    conn: &(impl SourceReadAccess + ?Sized),
    platform: DataSourcePlatform,
    cancel: &AtomicBool,
    progress: Option<&TimelineProgressCallback<'_>>,
) -> Result<String, TimelineProjectionError> {
    use sha2::Digest;
    let catalog = persistence_source::runtime::open_source_for_read(conn)?;
    let source = persistence_source::control::source_id(conn)?
        .ok_or_else(|| TimelineProjectionError::Other("source identity is missing".into()))?;
    let snapshot = catalog.snapshot();
    let mut hasher = sha2::Sha256::new();
    hasher.update(platform.as_storage_str());
    let mut cursor = None;
    let total = catalog.catalog_count(&snapshot, &source)?;
    let mut processed = 0;
    if let Some(progress) = progress {
        progress(TimelineWork::TimelineIdentity, 0, Some(total));
    }
    loop {
        ensure_active(cancel)?;
        let page = catalog.catalog_list_all(
            &snapshot,
            &source,
            cursor.as_deref(),
            ScanDirection::Forward,
            512,
        )?;
        processed += page.records.len() as u64;
        for record in page.records {
            ensure_active(cancel)?;
            let bytes = serde_json::to_vec(&record)
                .map_err(|error| TimelineProjectionError::Other(error.to_string()))?;
            hasher.update((bytes.len() as u64).to_be_bytes());
            hasher.update(bytes);
        }
        if let Some(progress) = progress {
            progress(TimelineWork::TimelineIdentity, processed, Some(total));
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(format!(
                "file-activity-v2:{}",
                hex::encode(hasher.finalize())
            ));
        }
    }
}

pub(super) fn materialize(
    conn: &mut SourceWriteSession,
    platform: DataSourcePlatform,
    cancel: &AtomicBool,
    identity: &str,
    policy: timeline::TimelineProjectionPolicy,
    progress: Option<&TimelineProgressCallback<'_>>,
) -> Result<TimelineProjectionStats, TimelineProjectionError> {
    let store = persistence_source::runtime::open_store_for_write(conn)?
        .ok_or_else(|| TimelineProjectionError::Other("source generation is missing".into()))?;
    let source = persistence_source::control::source_id(conn)?
        .ok_or_else(|| TimelineProjectionError::Other("source identity is missing".into()))?;
    let meta = TimelineProjectionRepo::new(conn);
    meta.ensure_meta_table()?;
    let started = Instant::now();
    let current_complete = completed_input(&store, &source, identity)?;
    let file_done = current_complete && meta.is_done(FILE_PROJECTION_KEY, identity)?;
    let graph_done = current_complete && meta.is_done(GRAPH_PROJECTION_KEY, identity)?;
    if file_done && graph_done {
        return Ok(TimelineProjectionStats {
            already_projected: true,
            graph_complete: true,
            ..Default::default()
        });
    }
    let estimate = super::workspace::estimate(cancel)?;
    estimate
        .require(policy)
        .map_err(|error| attach_identity(error, identity))?;
    tracing::debug!(
        required_bytes = estimate.required_bytes,
        configured_bytes = policy.reservation_bytes()?,
        engine_retained_bytes = estimate.engine_retained_bytes,
        "Timeline projection parallel workspace planned"
    );
    drop(store);
    let mut generation = crate::postprocess_timing::measure("timelineGeneration", || {
        super::progress::prepare_generation(conn, &source, cancel, progress)
    })?;
    let store = generation.source_store().clone();
    let mut timings = TimelineWriteTimings::default();
    let mut commit_started = None;
    let work = ProjectionWork {
        source: &source,
        platform,
        cancel,
        identity,
        progress,
        file_done,
        graph_done,
        started,
    };
    let (outcome, events_elapsed_ms, graph_elapsed_ms, publication) =
        conn.with_immediate_tx(|transaction| {
            let publication = generation
                .bind(transaction)
                .map_err(|error| TimelineProjectionError::Other(error.to_string()))?;
            let (outcome, events_elapsed_ms, graph_elapsed_ms) =
                work.project(transaction, &store, &mut timings)?;
            ensure_active(cancel)?;
            commit_started = Some(Instant::now());
            Ok::<_, TimelineProjectionError>((
                outcome,
                events_elapsed_ms,
                graph_elapsed_ms,
                publication,
            ))
        })?;
    if let Some(commit_started) = commit_started {
        timings.graph_commit += commit_started.elapsed();
    }
    drop(publication);
    generation.commit();
    projection_stats(
        outcome,
        timings,
        estimate,
        started,
        events_elapsed_ms,
        graph_elapsed_ms,
        policy,
    )
}

fn completed_input(
    store: &persistence_source::store::SourceStore,
    source: &str,
    identity: &str,
) -> Result<bool, TimelineProjectionError> {
    Ok(meta::is_timeline_projection_complete(
        store, source, identity,
    )?)
}

fn projection_stats(
    outcome: SegmentedReplaceOutcome,
    timings: TimelineWriteTimings,
    estimate: super::workspace::WorkspaceEstimate,
    started: Instant,
    events_elapsed_ms: u128,
    graph_elapsed_ms: u128,
    policy: timeline::TimelineProjectionPolicy,
) -> Result<TimelineProjectionStats, TimelineProjectionError> {
    Ok(TimelineProjectionStats {
        inserted_count: outcome.inserted_records,
        elapsed_ms: started.elapsed().as_millis(),
        events_elapsed_ms,
        graph_elapsed_ms,
        timings,
        already_projected: false,
        graph_complete: true,
        warnings: Vec::new(),
        workspace_required_bytes: estimate.required_bytes,
        workspace_available_bytes: policy.reservation_bytes()?,
        workspace_segments: outcome.segments,
        workspace_max_segment_bytes: outcome.max_segment_bytes,
        workspace_engine_retained_bytes: estimate.engine_retained_bytes,
        commit_count: outcome.segments,
        native_writes: outcome.native_writes,
    })
}

fn attach_identity(error: TimelineProjectionError, identity: &str) -> TimelineProjectionError {
    match error {
        TimelineProjectionError::WorkspaceLimit {
            required_bytes,
            available_bytes,
            ..
        } => TimelineProjectionError::WorkspaceLimit {
            required_bytes,
            available_bytes,
            identity: identity.to_owned(),
        },
        other => other,
    }
}

pub(super) struct FileEventStream<'a> {
    pub(super) source: &'a str,
    pub(super) platform: DataSourcePlatform,
    pub(super) cancel: &'a AtomicBool,
    pub(super) identity: &'a str,
    pub(super) timings: &'a mut TimelineWriteTimings,
    pub(super) progress: Option<&'a TimelineProgressCallback<'a>>,
}

pub(super) fn stream_file_events(
    timeline: &TimelineRecordStore,
    catalog: CatalogRecordStore,
    request: FileEventStream<'_>,
) -> Result<SegmentedReplaceOutcome, TimelineProjectionError> {
    let FileEventStream {
        source,
        platform,
        cancel,
        identity,
        timings,
        progress,
    } = request;
    let snapshot = catalog.read_snapshot();
    let total = catalog.count(&snapshot, Some(source))?;
    let mut processed = 0;
    if let Some(progress) = progress {
        progress(TimelineWork::TimelineEvents, 0, Some(total));
    }
    let mut cursor = None;
    let mut complete = false;
    let next_batch = move || {
        if complete {
            return Ok(None);
        }
        loop {
            ensure_active(cancel)?;
            let page = catalog.list_all(
                &snapshot,
                source,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )?;
            let mut events = Vec::new();
            processed += page.records.len() as u64;
            for record in page.records {
                if eligible(&record, platform) {
                    events.extend(file_events_for_record(record, source, platform));
                }
            }
            if let Some(progress) = progress {
                progress(TimelineWork::TimelineEvents, processed, Some(total));
            }
            cursor = page.next_cursor;
            if !events.is_empty() {
                complete = cursor.is_none();
                return Ok(Some(events));
            }
            if cursor.is_none() {
                complete = true;
                return Ok(None);
            }
        }
    };
    let commit_started = Instant::now();
    let outcome = generation::replace_timeline_by_parser_prefix_parallel(
        timeline,
        source,
        "timeline.file_",
        identity,
        WriteDurability::SyncAll,
        cancel,
        next_batch,
    )
    .map_err(|error| match error {
        persistence_source::store::TimelineStreamError::Storage(error) => {
            TimelineProjectionError::Storage(error)
        }
        persistence_source::store::TimelineStreamError::Producer(error) => error,
    })?;
    timings.event_commit += commit_started.elapsed();
    ensure_active(cancel)?;
    Ok(outcome)
}

pub(super) fn file_events_for_record(
    record: persistence_source::store::FileEntryRecord,
    source: &str,
    platform: DataSourcePlatform,
) -> Vec<TimelineRecord> {
    let file = persistence_source::repositories::file_entry(record);
    timeline::project_file_activity(&file)
        .into_iter()
        .map(|mut event| {
            event.attrs.insert(
                "platform".into(),
                serde_json::Value::String(platform.as_storage_str().into()),
            );
            TimelineRecord {
                id: event.id.0,
                data_source_id: source.into(),
                source_object_id: event.source_object_id,
                parent_kind: persistence_source::store::TimelineParentKind::File,
                event_type: event.event_type,
                timestamp: event.timestamp,
                title: event.title,
                description: event.description,
                parser_id: event.parser_id,
                parser_version: event.parser_version,
                confidence: event.confidence,
                source_attribution: event.source_attribution,
                attrs: event.attrs,
            }
        })
        .collect()
}

pub(super) fn eligible(
    record: &persistence_source::store::FileEntryRecord,
    platform: DataSourcePlatform,
) -> bool {
    if record.entry_type != persistence_source::store::CatalogEntryType::File {
        return false;
    }
    if platform != DataSourcePlatform::Windows {
        return !record.read_only;
    }
    if record.system || record.name.starts_with('$') {
        return false;
    }
    let path =
        analysis_core::analysis_service::normalize_evidence_path(&record.path).to_ascii_lowercase();
    ![
        "windows/",
        "program files/",
        "program files (x86)/",
        "programdata/",
        "system volume information/",
    ]
    .iter()
    .any(|prefix| path.trim_start_matches('/').starts_with(prefix))
}

pub(super) fn ensure_active(cancel: &AtomicBool) -> Result<(), TimelineProjectionError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(TimelineProjectionError::Cancelled);
    }
    Ok(())
}
