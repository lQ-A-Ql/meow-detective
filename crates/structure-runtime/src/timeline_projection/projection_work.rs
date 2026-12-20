use super::fjall::{stream_file_events, FileEventStream};
use super::{
    TimelineProgressCallback, TimelineProjectionError, TimelineWriteTimings, FILE_PROJECTION_KEY,
    GRAPH_PROJECTION_KEY,
};
use domain::DataSourcePlatform;
use persistence_source::repositories::TimelineProjectionRepo;
use persistence_source::store::CatalogRecordStore;
use persistence_source::store::SegmentedReplaceOutcome;
use persistence_source::store::SourceStore;
use persistence_source::store::TimelineRecordStore;
use persistence_source::SourceWriteTx;
use std::{sync::atomic::AtomicBool, time::Instant};

pub(super) struct ProjectionWork<'a> {
    pub(super) source: &'a str,
    pub(super) platform: DataSourcePlatform,
    pub(super) cancel: &'a AtomicBool,
    pub(super) identity: &'a str,
    pub(super) progress: Option<&'a TimelineProgressCallback<'a>>,
    pub(super) file_done: bool,
    pub(super) graph_done: bool,
    pub(super) started: Instant,
}

impl ProjectionWork<'_> {
    pub(super) fn project(
        &self,
        transaction: &SourceWriteTx<'_>,
        store: &SourceStore,
        timings: &mut TimelineWriteTimings,
    ) -> Result<(SegmentedReplaceOutcome, u128, u128), TimelineProjectionError> {
        let Self {
            source,
            platform,
            cancel,
            identity,
            progress,
            ..
        } = *self;
        let timeline = TimelineRecordStore::from_source_store(store.clone());
        let meta = TimelineProjectionRepo::new(transaction);
        let outcome = if self.file_done {
            None
        } else {
            let outcome = crate::postprocess_timing::measure("timelineEvents", || {
                stream_file_events(
                    &timeline,
                    CatalogRecordStore::from_source_store(store.clone()),
                    FileEventStream {
                        source,
                        platform,
                        cancel,
                        identity,
                        timings: &mut *timings,
                        progress,
                    },
                )
            })?;
            meta.mark_done(FILE_PROJECTION_KEY, outcome.inserted_records, identity)?;
            Some(outcome)
        };
        let events_elapsed_ms = self.started.elapsed().as_millis();
        let graph_started = Instant::now();
        if !self.graph_done {
            crate::postprocess_timing::measure("timelineGraph", || {
                super::graph::project(transaction, &timeline, source, cancel, timings, progress)
            })?;
            meta.mark_done(GRAPH_PROJECTION_KEY, 0, identity)?;
        }
        let outcome = outcome.unwrap_or(SegmentedReplaceOutcome {
            inserted_records: 0,
            deleted_records: 0,
            segments: 0,
            max_segment_bytes: 0,
            native_writes: Default::default(),
        });
        Ok((
            outcome,
            events_elapsed_ms,
            graph_started.elapsed().as_millis(),
        ))
    }
}
