use domain::evidence_task::{CarvingRejection, CarvingSummary};
use domain::{CaseId, DataSourceId};
use evidence_core::carving::{
    CarveCandidate, CarveError, CarveLimits, CarveScope, CarveStatus, ScanRequest,
};
use rusqlite::Connection;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use transport::CommandError;

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Png,
    Zip,
}

impl Format {
    fn validator(self) -> &'static str {
        match self {
            Self::Png => evidence_core::carving::PNG_VALIDATOR_VERSION,
            Self::Zip => evidence_core::carving::ZIP_VALIDATOR_VERSION,
        }
    }
}

pub(crate) fn execute(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    range: super::access::CarvingRange<'_>,
    format: Format,
    read_scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
    cancel: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<CarvingSummary, CommandError> {
    read_scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    let (factory, scope) = super::access::prepare(conn, root, case, range, format.validator())?;
    let _permit = source_kernel::resource_budget::global_pool()
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes: 16 * source_kernel::resource_budget::MIB,
                workers: 1,
                ..Default::default()
            },
            Some(cancel),
        )
        .map_err(CommandError::from_typed_service_error)?;
    let source = source_kernel::source_db::open_ready_source_by_id(
        conn,
        root,
        case,
        &DataSourceId(scope.source_id.clone()),
    )
    .map_err(CommandError::from_service_error)?;
    source
        .connection
        .busy_timeout(Duration::from_millis(200))
        .map_err(CommandError::from_service_error)?;
    let _fence = read_scope.fence_connection(&source.connection);
    let reader = factory
        .open_reader_with_cancel(cancel)
        .map_err(|_| CommandError::internal("Cannot acquire carving reader"))?;
    let reader = read_scope
        .wrap(reader)
        .map_err(CommandError::from_service_error)?;
    let stop = AtomicBool::new(false);
    let (sender, receiver) = crossbeam_channel::bounded(128);
    let mut summary = CarvingSummary {
        range_offset: scope.offset,
        range_length: scope.length,
        ..Default::default()
    };
    let result = std::thread::scope(|threads| {
        let stop_ref = &stop;
        let scope_ref = &scope;
        let producer =
            threads.spawn(move || produce(sender, reader, scope_ref, stop_ref, progress, format));
        let consumed = consume(
            ConsumerContext {
                conn: &source.connection,
                root,
                case,
                source: &DataSourceId(scope.source_id.clone()),
                source_revision: read_scope.source(),
                cancel,
                stop: &stop,
            },
            receiver,
            &mut summary,
        );
        stop.store(true, Ordering::Release);
        let produced = producer
            .join()
            .map_err(|_| CommandError::internal("Carving producer failed"));
        consumed?;
        produced?.map_err(core_error)
    })?;
    factory
        .validate_snapshot()
        .map_err(|_| CommandError::security("Carving evidence changed"))?;
    if super::access::source_revision_for(conn, root, case, &scope.source_id, format.validator())?
        != scope.revision
    {
        return Err(CommandError::security("Carving evidence changed"));
    }
    read_scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    summary.scanned_bytes = result.scanned_bytes;
    summary.candidates = result.candidates;
    summary.complete = result.complete;
    summary.partial = result.partial;
    summary.rejected = result.rejected;
    Ok(summary)
}

fn produce(
    sender: crossbeam_channel::Sender<CarveCandidate>,
    mut reader: Box<dyn evidence_core::EvidenceReader>,
    scope: &CarveScope,
    stop: &AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
    format: Format,
) -> Result<evidence_core::carving::ScanReport, CarveError> {
    let request = ScanRequest {
        scope,
        limits: CarveLimits::default(),
        cancel: stop,
        progress,
    };
    let emit = |mut candidate| loop {
        if stop.load(Ordering::Acquire) {
            return Err(CarveError::Cancelled);
        }
        match sender.send_timeout(candidate, Duration::from_millis(50)) {
            Ok(()) => return Ok(()),
            Err(crossbeam_channel::SendTimeoutError::Timeout(value)) => candidate = value,
            Err(crossbeam_channel::SendTimeoutError::Disconnected(_)) => {
                return Err(CarveError::ConsumerStopped)
            }
        }
    };
    match format {
        Format::Png => evidence_core::carving::scan_png(&mut *reader, request, emit),
        Format::Zip => evidence_core::carving::scan_zip(&mut *reader, request, emit),
    }
}

struct ConsumerContext<'a> {
    conn: &'a Connection,
    root: &'a Path,
    case: &'a CaseId,
    source: &'a DataSourceId,
    source_revision: &'a domain::structure::SourceRevisionRef,
    cancel: &'a AtomicBool,
    stop: &'a AtomicBool,
}

fn consume(
    context: ConsumerContext<'_>,
    receiver: crossbeam_channel::Receiver<CarveCandidate>,
    summary: &mut CarvingSummary,
) -> Result<(), CommandError> {
    let mut batch = Vec::with_capacity(128);
    loop {
        if context.cancel.load(Ordering::Acquire) {
            context.stop.store(true, Ordering::Release);
            return Err(CommandError::cancelled("Carving cancelled"));
        }
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(candidate) if candidate.status == CarveStatus::Complete => batch.push(candidate),
            Ok(candidate) => {
                if summary.rejections.len() < 64 {
                    summary.rejections.push(CarvingRejection {
                        offset: candidate.offset,
                        status: format!("{:?}", candidate.status).to_ascii_lowercase(),
                        reason: candidate.reason.into(),
                    });
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
        if batch.len() == 128 {
            flush(
                context.conn,
                context.root,
                context.case,
                context.source,
                context.source_revision,
                &mut batch,
                summary,
                context.cancel,
            )?;
        }
    }
    flush(
        context.conn,
        context.root,
        context.case,
        context.source,
        context.source_revision,
        &mut batch,
        summary,
        context.cancel,
    )
}
fn flush(
    conn: &Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    source_revision: &domain::structure::SourceRevisionRef,
    batch: &mut Vec<CarveCandidate>,
    summary: &mut CarvingSummary,
    cancel: &AtomicBool,
) -> Result<(), CommandError> {
    let artifacts =
        super::persistence::persist(conn, root, case, source, source_revision, batch, cancel)?;
    for artifact in artifacts {
        if summary.artifacts.len() < 128 {
            summary.artifacts.push(artifact);
        } else {
            summary.artifacts_truncated = true;
        }
    }
    batch.clear();
    Ok(())
}
pub(super) fn core_error(error: CarveError) -> CommandError {
    match error {
        CarveError::Cancelled => CommandError::cancelled("Carving cancelled"),
        CarveError::InvalidRange | CarveError::Limit => {
            CommandError::invalid_input(error.to_string())
        }
        _ => CommandError::internal("Carving read or producer failed"),
    }
}
