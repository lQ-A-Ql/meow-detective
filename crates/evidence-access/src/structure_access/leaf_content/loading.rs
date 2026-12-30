use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{ByteRange, NativeReadService, NativeReadServiceKind};
use evidence_core::EvidenceReader;
use source_kernel::resources::Resources;
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::global_leaf_cache;
use source_kernel::source_runtime::ConsumerTarget;
use source_kernel::source_runtime::GoalId;
use source_kernel::source_runtime::HostIoDomainId;
use source_kernel::source_runtime::LeafAdmissionError;
use source_kernel::source_runtime::LeafConsumer;
use source_kernel::source_runtime::LeafReadKey;
use source_kernel::source_runtime::VerifiedLeafBuffer;

use super::{cache_io, invalid, LeafContentReader};

impl LeafContentReader {
    pub(super) fn load_unit(
        &mut self,
        key: &LeafReadKey,
        range: ByteRange,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        service: &mut NativeReadService,
    ) -> io::Result<Arc<VerifiedLeafBuffer>> {
        let scope = &self.scope;
        let inner = &mut self.inner;
        let consumer = &self.consumer;
        let host_domain = &self.host_domain;
        let result = if self.fresh {
            global_leaf_cache().invalidate_key(key).map_err(cache_io)?;
            global_leaf_cache().fetch_fresh(
                key,
                range,
                cancel,
                deadline,
                || scope.validate_cached(),
                |control_cancel| {
                    Self::read_service(
                        inner.as_mut(),
                        key,
                        range,
                        consumer,
                        host_domain,
                        control_cancel,
                        deadline,
                        || evidence_core::reader::check_read_control(control_cancel, deadline),
                        service,
                    )
                },
            )
        } else {
            global_leaf_cache().fetch(
                key,
                range,
                cancel,
                deadline,
                || scope.validate_cached(),
                |control| {
                    let cancel = control.cancel_flag()?;
                    Self::read_service(
                        inner.as_mut(),
                        key,
                        range,
                        consumer,
                        host_domain,
                        cancel,
                        None,
                        || control.check_io(),
                        service,
                    )
                },
            )
        };
        let buffer = result.map_err(cache_io)?;
        service.unit_sha256 = Some(buffer.witness().content_sha256.clone());
        Ok(buffer)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_service(
        inner: &mut dyn EvidenceReader,
        key: &LeafReadKey,
        range: ByteRange,
        consumer: &LeafConsumer,
        host_domain: &HostIoDomainId,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        check: impl Fn() -> io::Result<()>,
        service: &mut NativeReadService,
    ) -> io::Result<Vec<u8>> {
        service.kind = NativeReadServiceKind::Loaded;
        check()?;
        let mut permit = global_leaf_admission()
            .acquire(
                key.clone(),
                range,
                consumer.clone(),
                host_domain.clone(),
                cancel,
                deadline,
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                &check,
            )
            .map_err(admission_io)?;
        check()?;
        inner.validate_read_scope()?;
        inner.seek(std::io::SeekFrom::Start(range.start()))?;
        let mut bytes = vec![0; range.length() as usize];
        let mut completed = 0;
        while completed < bytes.len() {
            check()?;
            permit.check_active().map_err(admission_io)?;
            let before = inner.read_metrics().stored_bytes;
            let result = inner.read_with_control(&mut bytes[completed..], cancel, deadline);
            let stored = inner
                .read_metrics()
                .stored_bytes
                .checked_sub(before)
                .ok_or_else(|| invalid("leaf physical read counters decreased"))?;
            permit.record_service_bytes(stored).map_err(admission_io)?;
            service.stored_bytes += stored;
            let count = result?;
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "leaf verification unit ended early",
                ));
            }
            completed += count;
            service.decoded_bytes = completed as u64;
        }
        inner.validate_read_scope()?;
        check()?;
        permit.finish(service.stored_bytes).map_err(admission_io)?;
        Ok(bytes)
    }
}

pub(super) fn read_consumer(demand: &domain::structure::ReadDemand) -> io::Result<LeafConsumer> {
    let goal = GoalId::new(format!("{:?}", demand.intent)).map_err(io::Error::other)?;
    let attempt_id = demand
        .attempt
        .as_ref()
        .map_or("registered-read", |attempt| attempt.attempt_id.as_str());
    Ok(LeafConsumer {
        target: ConsumerTarget::new(goal, attempt_id, &demand.target_fingerprint)
            .map_err(io::Error::other)?,
        priority: demand.priority,
        deadline_unix_ms: demand.deadline_unix_ms,
    })
}

fn admission_io(error: LeafAdmissionError) -> io::Error {
    let kind = match &error {
        LeafAdmissionError::DeadlineExceeded => io::ErrorKind::TimedOut,
        LeafAdmissionError::Cancelled => io::ErrorKind::Interrupted,
        LeafAdmissionError::Resource(resource) => resource.as_ref().into_io().kind(),
        LeafAdmissionError::Control(error) => error.kind(),
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, error)
}

#[cfg(test)]
#[path = "../../../tests/unit/leaf_admission_error.rs"]
mod tests;
