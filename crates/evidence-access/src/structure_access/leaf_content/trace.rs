use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    BackingVersionRef, ByteRange, NativeReadService, NativeReadTraceAttempt, NativeReadTraceKind,
    ReadOperationPlan, ReadPriority,
};
use evidence_core::reader::NativeReadTraceSink;
use source_kernel::source_runtime::read_scope::SourceReadScope;

use crate::structure_access::operation_reader::trace::{Trace, TraceControl};

struct Producer {
    unit_key: String,
    range: ByteRange,
    sequence: u64,
}

pub(super) struct LeafTrace {
    plan: Arc<ReadOperationPlan>,
    trace: Trace,
    producer: Option<Producer>,
}

pub(super) struct LeafAttempt {
    attempt: Option<NativeReadTraceAttempt>,
    range: ByteRange,
    cached_from: Option<u64>,
}

impl LeafTrace {
    pub(super) fn new(plan: Arc<ReadOperationPlan>, priority: ReadPriority) -> Self {
        Self {
            plan,
            trace: Trace::new(priority),
            producer: None,
        }
    }

    pub(super) fn bind(
        &mut self,
        sink: Arc<dyn NativeReadTraceSink>,
        scope: &SourceReadScope,
        size: u64,
    ) -> io::Result<bool> {
        self.trace.bind(sink, scope, size, &self.plan)
    }

    pub(super) fn clear_page(&mut self) {
        self.producer = None;
    }

    pub(super) fn begin(
        &mut self,
        backing: &BackingVersionRef,
        range: ByteRange,
        unit_key: &str,
    ) -> io::Result<LeafAttempt> {
        self.trace.plan(&self.plan, range)?;
        let cached_from = self
            .producer
            .as_ref()
            .filter(|producer| {
                producer.unit_key == unit_key
                    && producer.range.start() <= range.start()
                    && producer.range.end() >= range.end()
            })
            .map(|producer| producer.sequence);
        let kind = if cached_from.is_some() {
            NativeReadTraceKind::CacheReuse
        } else {
            NativeReadTraceKind::Leaf
        };
        let attempt = self.trace.begin(
            &self.plan.root_operation_id,
            range,
            "backing",
            None,
            kind,
            cached_from.is_none().then_some(backing),
        )?;
        Ok(LeafAttempt {
            attempt,
            range,
            cached_from,
        })
    }

    pub(super) fn finish(
        &mut self,
        attempt: LeafAttempt,
        result: &io::Result<usize>,
        output: &[u8],
        service: &NativeReadService,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<()> {
        let bytes = result.as_ref().map(|count| &output[..*count]);
        let bytes_read = if attempt.cached_from.is_some() {
            0
        } else {
            result.as_ref().copied().unwrap_or(0) as u64
        };
        let recorded = (matches!(
            service.kind,
            domain::structure::NativeReadServiceKind::Loaded
        ) || service.unit_sha256.is_some())
        .then_some(service);
        let sequence = self.trace.finish_bytes_with_service(
            attempt.attempt,
            bytes,
            bytes_read,
            attempt.cached_from,
            recorded,
            TraceControl { cancel, deadline },
        )?;
        self.producer = match (result, sequence) {
            (Ok(_), Some(sequence)) => Some(Producer {
                unit_key: service.unit_key.clone(),
                range: attempt.range,
                sequence,
            }),
            _ => None,
        };
        Ok(())
    }
}
