use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    NativeReadPlanRef, NativeReadTraceBinding, NativeReadTraceRef, VerificationReceipt,
};
use evidence_core::{
    reader::{NativeReadTraceSession, ReaderResourceHold},
    EvidenceReader,
};

use crate::source_runtime::{
    range_view::{check_active, VerifiedView},
    read_scope::SourceReadScope,
};

use super::{read_digest, ValidatedReceipt, VerificationBatch, VerificationRequest};

impl VerificationBatch {
    pub(super) fn build_receipt(
        &self,
        scope: SourceReadScope,
        request: &VerificationRequest<'_>,
        failed: Arc<AtomicBool>,
        cancel: &AtomicBool,
        open: impl FnOnce() -> io::Result<Box<dyn EvidenceReader>>,
    ) -> io::Result<Arc<ValidatedReceipt>> {
        let trace = self.trace_writer(&scope, request, cancel)?;
        let mut reader = scope.wrap_for_bounded_read(open()?)?;
        if request.fresh {
            reader.configure_fresh_read();
        }
        let trace = match trace {
            Some(trace) => {
                if !reader.bind_operation_trace(trace.clone())? {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "selected read plan requires native trace support",
                    ));
                }
                Some(trace)
            }
            None => None,
        };
        let reservation = read_reservation(reader.as_ref(), request.demand)?;
        let mut view = VerifiedView::new(
            reader,
            request.demand.ranges.clone(),
            cancel,
            request.demand.deadline_unix_ms,
        )?;
        let (actual, bytes_verified) =
            read_digest(&mut view, request.demand, cancel, &self.verified_bytes)?;
        drop(view);
        drop(reservation);
        if request
            .expected_sha256
            .is_some_and(|expected| actual != expected)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "verification output digest mismatch",
            ));
        }
        if bytes_verified != request.demand.ranges.covered_bytes() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "verification coverage is incomplete",
            ));
        }
        scope.validate_full()?;
        check_active(cancel, request.demand.deadline_unix_ms)?;
        let native_trace = trace
            .as_ref()
            .map(|trace| trace.finish(&actual))
            .transpose()?;
        let receipt = self.receipt_body(&scope, request, actual, bytes_verified, native_trace)?;
        scope.validate_full()?;
        check_active(cancel, request.demand.deadline_unix_ms)?;
        let reservation = crate::resource_budget::global_pool()
            .try_acquire(
                crate::resource_budget::Resources {
                    bytes: 4096 + scope.dependencies().len() as u64 * 256,
                    ..Default::default()
                },
                None,
            )
            .map_err(crate::resource_budget::ResourceError::into_io)?;
        Ok(Arc::new(ValidatedReceipt {
            receipt,
            scope,
            _reservation: Some(Arc::new(reservation)),
            failed,
        }))
    }

    fn receipt_body(
        &self,
        scope: &SourceReadScope,
        request: &VerificationRequest<'_>,
        actual: String,
        bytes_verified: u64,
        native_trace: Option<NativeReadTraceRef>,
    ) -> io::Result<VerificationReceipt> {
        let mut receipt = VerificationReceipt {
            id: String::new(),
            source_revision: scope.source().clone(),
            dependency_revisions: scope.dependencies().to_vec(),
            scope_fingerprint: scope.fingerprint().into(),
            generation_identity: scope.generation_identity().into(),
            target_fingerprint: request.demand.target_fingerprint.clone(),
            adapter_version: request.adapter_version.into(),
            policy_version: request.policy_version.into(),
            ranges: request.demand.ranges.clone(),
            bytes_verified,
            output_sha256: actual,
            expected_sha256: request.expected_sha256.map(str::to_owned),
            verification: request.demand.verification,
            attempt: self.attempt.clone(),
            native_trace,
        };
        receipt.id = receipt.canonical_id().map_err(io::Error::other)?;
        receipt.validate().map_err(io::Error::other)?;
        Ok(receipt)
    }

    fn trace_writer(
        &self,
        scope: &SourceReadScope,
        request: &VerificationRequest<'_>,
        cancel: &AtomicBool,
    ) -> io::Result<Option<Arc<dyn NativeReadTraceSession>>> {
        let Some(plan) = request.selected_plan else {
            return Ok(None);
        };
        let Some(factory) = &self.trace else {
            return Ok(None);
        };
        let selected_plan = NativeReadPlanRef::from_plan(plan).map_err(io::Error::other)?;
        if request.demand.ranges.covered_bytes() == 0 {
            return Ok(None);
        }
        factory
            .begin(
                NativeReadTraceBinding {
                    source_revision: scope.source().clone(),
                    dependency_revisions: scope.dependencies().to_vec(),
                    scope_fingerprint: scope.fingerprint().into(),
                    generation_identity: scope.generation_identity().into(),
                    target_fingerprint: request.demand.target_fingerprint.clone(),
                    ranges: request.demand.ranges.clone(),
                    attempt: self.attempt.clone(),
                    selected_plan,
                },
                cancel,
            )
            .map(Some)
    }
}

fn read_reservation(
    reader: &dyn EvidenceReader,
    demand: &domain::structure::ReadDemand,
) -> io::Result<Arc<dyn ReaderResourceHold>> {
    let bytes = super::digest::buffer_bytes(demand);
    match reader.reserve_work(bytes)? {
        Some(reservation) => Ok(reservation),
        None => Ok(Arc::new(
            crate::resource_budget::global_pool()
                .try_acquire(
                    crate::resource_budget::Resources {
                        bytes,
                        ..Default::default()
                    },
                    None,
                )
                .map_err(crate::resource_budget::ResourceError::into_io)?,
        )),
    }
}
