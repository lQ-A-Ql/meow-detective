use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{ByteRange, NativeReadService, NativeReadServiceKind};
use evidence_core::EvidenceReader;
use source_kernel::{
    resource_budget::Resources,
    source_runtime::{
        leaf_admission::{global_leaf_admission, LeafAdmissionError},
        leaf_cache::{global_leaf_cache, VerifiedLeafBuffer},
        leaf_schedule::{ConsumerTarget, GoalId, HostIoDomainId, LeafConsumer, LeafReadKey},
    },
};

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
        let demand = &self.demand;
        let host_domain = &self.host_domain;
        let result = if self.fresh {
            global_leaf_cache().invalidate_key(key).map_err(cache_io)?;
            global_leaf_cache().fetch_fresh(
                key,
                range,
                cancel,
                deadline,
                || scope.validate(),
                |control_cancel| {
                    Self::read_service(
                        inner.as_mut(),
                        key,
                        range,
                        demand,
                        host_domain,
                        control_cancel,
                        deadline,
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
                || scope.validate(),
                |control| {
                    let cancel = control.cancel_flag()?;
                    Self::read_service(
                        inner.as_mut(),
                        key,
                        range,
                        demand,
                        host_domain,
                        cancel,
                        None,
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
        demand: &domain::structure::ReadDemand,
        host_domain: &HostIoDomainId,
        read_cancel: &AtomicBool,
        read_deadline: Option<u64>,
        admission_cancel: &AtomicBool,
        admission_deadline: Option<u64>,
        check: impl Fn() -> io::Result<()>,
        service: &mut NativeReadService,
    ) -> io::Result<Vec<u8>> {
        service.kind = NativeReadServiceKind::Loaded;
        let before = inner.read_metrics().stored_bytes;
        let result = Self::read_physical(
            inner,
            key,
            range,
            demand,
            host_domain,
            read_cancel,
            read_deadline,
            admission_cancel,
            admission_deadline,
            check,
            &mut service.decoded_bytes,
        );
        service.stored_bytes = match &result {
            Ok((_, stored)) => *stored,
            Err(_) => inner
                .read_metrics()
                .stored_bytes
                .checked_sub(before)
                .ok_or_else(|| invalid("leaf physical read counters decreased"))?,
        };
        result.map(|(bytes, _)| bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_physical(
        inner: &mut dyn EvidenceReader,
        key: &LeafReadKey,
        range: ByteRange,
        demand: &domain::structure::ReadDemand,
        host_domain: &HostIoDomainId,
        read_cancel: &AtomicBool,
        read_deadline: Option<u64>,
        admission_cancel: &AtomicBool,
        admission_deadline: Option<u64>,
        check: impl Fn() -> io::Result<()>,
        decoded_bytes: &mut u64,
    ) -> io::Result<(Vec<u8>, u64)> {
        check()?;
        let consumer = LeafConsumer {
            target: ConsumerTarget::new(
                GoalId::new(format!("{:?}", demand.intent)).map_err(io::Error::other)?,
                demand
                    .attempt
                    .as_ref()
                    .map_or("registered-read", |attempt| attempt.attempt_id.as_str()),
                &demand.target_fingerprint,
            )
            .map_err(io::Error::other)?,
            priority: demand.priority,
            deadline_unix_ms: demand.deadline_unix_ms,
        };
        let mut permit = global_leaf_admission()
            .acquire(
                key.clone(),
                range,
                consumer,
                host_domain.clone(),
                admission_cancel,
                admission_deadline,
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
        let stored_before = inner.read_metrics().stored_bytes;
        while completed < bytes.len() {
            check()?;
            permit.check_active().map_err(admission_io)?;
            let count =
                inner.read_with_control(&mut bytes[completed..], read_cancel, read_deadline)?;
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "leaf verification unit ended early",
                ));
            }
            completed += count;
            *decoded_bytes = completed as u64;
        }
        let stored = inner
            .read_metrics()
            .stored_bytes
            .checked_sub(stored_before)
            .ok_or_else(|| invalid("leaf physical read counters decreased"))?;
        let stored = if stored == 0 { range.length() } else { stored };
        permit.record_service_bytes(stored).map_err(admission_io)?;
        inner.validate_read_scope()?;
        check()?;
        permit.finish(stored).map_err(admission_io)?;
        Ok((bytes, stored))
    }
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
