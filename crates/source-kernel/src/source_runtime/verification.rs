use std::{
    collections::BTreeMap,
    io::{self, Read},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::{
    ReadDemand, StructureAttemptRef, VerificationReceipt, VerificationReceiptIdentity,
};
use evidence_core::{reader::ReaderResourceHold, EvidenceReader};
use sha2::{Digest, Sha256};

use super::{
    range_view::{check_active, VerifiedView},
    read_scope::SourceReadScope,
};

mod build;
mod receipt;

const MAX_RECEIPTS: usize = 4096;
type Entry = Arc<receipt::ReceiptEntry>;

pub struct ValidatedReceipt {
    receipt: VerificationReceipt,
    scope: SourceReadScope,
    _reservation: Option<Arc<dyn ReaderResourceHold>>,
    failed: Arc<AtomicBool>,
}

impl std::fmt::Debug for ValidatedReceipt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ValidatedReceipt")
            .field("receipt", &self.receipt)
            .finish_non_exhaustive()
    }
}

impl ValidatedReceipt {
    pub fn publication_guard(&self) -> super::publication_guard::SourcePublicationGuard {
        super::publication_guard::SourcePublicationGuard::verified(
            self.scope.clone(),
            self.failed.clone(),
        )
    }

    pub fn receipt(&self) -> &VerificationReceipt {
        &self.receipt
    }

    pub fn fence_connection<'a>(
        &self,
        connection: &'a rusqlite::Connection,
    ) -> super::lease::SourcePublicationFence<'a> {
        super::lease::SourcePublicationFence::install_verified_scope(
            connection,
            self.scope.clone(),
            self.failed.clone(),
        )
    }

    pub fn validate(&self) -> io::Result<()> {
        self.validate_epoch()?;
        self.scope.validate()
    }

    pub fn validate_epoch(&self) -> io::Result<()> {
        if self.failed.load(Ordering::Acquire) {
            return Err(io::Error::other("verification window failed"));
        }
        self.scope.validate_epoch()
    }
}

pub struct VerificationBatch {
    attempt: StructureAttemptRef,
    entries: Mutex<BTreeMap<String, Entry>>,
    failures: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
    verified_bytes: AtomicU64,
    reused_receipts: AtomicU64,
    peak_retained_receipts: AtomicU64,
    deep: bool,
    trace: Option<Arc<dyn evidence_core::reader::NativeReadTraceFactory>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationBatchStats {
    pub verified_bytes: u64,
    pub reused_receipts: u64,
    pub source_scopes: usize,
    pub retained_receipts: usize,
    pub peak_retained_receipts: u64,
}

pub struct VerificationRequest<'request> {
    pub demand: &'request ReadDemand,
    pub adapter_version: &'request str,
    pub policy_version: &'request str,
    pub expected_sha256: Option<&'request str>,
    pub fresh: bool,
    pub selected_plan: Option<&'request domain::structure::ReadOperationPlan>,
}

impl VerificationBatch {
    pub fn new(attempt: Option<StructureAttemptRef>) -> io::Result<Self> {
        let attempt = attempt.unwrap_or_else(|| StructureAttemptRef {
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner: "read-verification".into(),
        });
        if attempt.attempt_id.is_empty() || attempt.owner.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "verification owner is missing",
            ));
        }
        Ok(Self {
            attempt,
            entries: Mutex::new(BTreeMap::new()),
            failures: Mutex::new(BTreeMap::new()),
            verified_bytes: AtomicU64::new(0),
            reused_receipts: AtomicU64::new(0),
            peak_retained_receipts: AtomicU64::new(0),
            deep: false,
            trace: None,
        })
    }

    pub fn new_deep(attempt: Option<StructureAttemptRef>) -> io::Result<Self> {
        let mut batch = Self::new(attempt)?;
        batch.deep = true;
        Ok(batch)
    }

    pub fn requires_input_verification(&self) -> bool {
        self.deep
    }

    pub fn with_native_trace(
        mut self,
        factory: Arc<dyn evidence_core::reader::NativeReadTraceFactory>,
    ) -> io::Result<Self> {
        if !self.entries.get_mut().map_err(lock_error)?.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "trace policy must be selected before verification",
            ));
        }
        self.trace = Some(factory);
        Ok(self)
    }

    pub fn stats(&self) -> io::Result<VerificationBatchStats> {
        Ok(VerificationBatchStats {
            verified_bytes: self.verified_bytes.load(Ordering::Acquire),
            reused_receipts: self.reused_receipts.load(Ordering::Acquire),
            source_scopes: self.failures.lock().map_err(lock_error)?.len(),
            retained_receipts: self.entries.lock().map_err(lock_error)?.len(),
            peak_retained_receipts: self.peak_retained_receipts.load(Ordering::Acquire),
        })
    }

    pub fn release_unused(&self) -> io::Result<()> {
        let mut entries = self.entries.lock().map_err(lock_error)?;
        release_unused(&mut entries)
    }

    pub fn restore(
        &self,
        receipt: VerificationReceipt,
        cancel: &AtomicBool,
        acquire_scope: impl FnOnce() -> io::Result<SourceReadScope>,
    ) -> io::Result<Arc<ValidatedReceipt>> {
        check_active(cancel, None)?;
        receipt
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if receipt.attempt != self.attempt {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "restored verification receipt belongs to another owner",
            ));
        }
        let entry = self.entry(&receipt.id)?;
        let build = match entry.acquire(cancel, None, false)? {
            receipt::ReceiptAccess::Ready(restored) => {
                if restored.receipt() != &receipt {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "restored verification receipt differs from its stored identity",
                    ));
                }
                self.reused_receipts.fetch_add(1, Ordering::AcqRel);
                return Ok(restored);
            }
            receipt::ReceiptAccess::Build(build) => build,
        };
        let result = self.restore_in_scope(receipt, acquire_scope()?, cancel);
        build.finish(&result)?;
        result
    }

    fn restore_in_scope(
        &self,
        receipt: VerificationReceipt,
        scope: SourceReadScope,
        cancel: &AtomicBool,
    ) -> io::Result<Arc<ValidatedReceipt>> {
        scope.validate()?;
        if receipt.source_revision != *scope.source()
            || receipt.dependency_revisions != scope.dependencies()
            || receipt.scope_fingerprint != scope.fingerprint()
            || receipt.generation_identity != scope.generation_identity()
        {
            return Err(io::Error::other(super::lease::SourceInvalidated));
        }
        let failed = self.failure_window(&scope)?;
        let reservation = crate::resource_budget::global_pool()
            .acquire(
                crate::resource_budget::Resources {
                    bytes: 4096 + scope.dependencies().len() as u64 * 256,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(crate::resource_budget::ResourceError::into_io)?;
        let restored = Arc::new(ValidatedReceipt {
            receipt,
            scope,
            _reservation: Some(Arc::new(reservation)),
            failed,
        });
        restored.validate_epoch()?;
        self.reused_receipts.fetch_add(1, Ordering::AcqRel);
        Ok(restored)
    }

    pub fn verify(
        &self,
        scope: SourceReadScope,
        request: VerificationRequest<'_>,
        cancel: &AtomicBool,
        open: impl FnOnce() -> io::Result<Box<dyn EvidenceReader>>,
    ) -> io::Result<Arc<ValidatedReceipt>> {
        check_active(cancel, request.demand.deadline_unix_ms)?;
        if request.demand.verification == domain::structure::ReadVerification::NativeChecksum {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native-checksum verification requires an admitted native verifier",
            ));
        }
        scope.validate()?;
        let failed = self.failure_window(&scope)?;
        if failed.load(Ordering::Acquire) {
            return Err(io::Error::other("verification window failed"));
        }
        if request.demand.source_revision != *scope.source()
            || request
                .demand
                .attempt
                .as_ref()
                .is_some_and(|attempt| *attempt != self.attempt)
            || request.adapter_version.is_empty()
            || request.policy_version.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "verification scope or owner differs",
            ));
        }
        let key = key(&scope, &request, &self.attempt)?;
        let entry = self.entry(&key)?;
        let build = match entry.acquire(cancel, request.demand.deadline_unix_ms, request.fresh)? {
            receipt::ReceiptAccess::Ready(receipt) => {
                self.reused_receipts.fetch_add(1, Ordering::AcqRel);
                return Ok(receipt);
            }
            receipt::ReceiptAccess::Build(build) => build,
        };
        let reference = scope.source().clone();
        let result = self.build_receipt(scope, &request, failed.clone(), cancel, open);
        if let Err(error) = &result {
            if let Some(failure) = receipt::scope_failure(error) {
                failed.store(true, Ordering::Release);
                if matches!(failure, receipt::ScopeFailure::ContentConflict) {
                    super::invalidate_source(&reference.case_id, &reference.source_id);
                }
            }
        }
        build.finish(&result)?;
        result
    }

    fn entry(&self, key: &str) -> io::Result<Entry> {
        let mut entries = self.entries.lock().map_err(lock_error)?;
        if entries.len() >= MAX_RECEIPTS && !entries.contains_key(key) {
            release_unused(&mut entries)?;
        }
        if entries.len() >= MAX_RECEIPTS && !entries.contains_key(key) {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "verification receipt bound exceeded",
            ));
        }
        let entry = entries
            .entry(key.into())
            .or_insert_with(|| Arc::new(receipt::ReceiptEntry::new()))
            .clone();
        self.peak_retained_receipts
            .fetch_max(entries.len() as u64, Ordering::AcqRel);
        Ok(entry)
    }

    fn failure_window(&self, scope: &SourceReadScope) -> io::Result<Arc<AtomicBool>> {
        let mut failures = self.failures.lock().map_err(lock_error)?;
        if failures.len() >= MAX_RECEIPTS && !failures.contains_key(scope.fingerprint()) {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "verification scope bound exceeded",
            ));
        }
        Ok(failures
            .entry(scope.fingerprint().into())
            .or_default()
            .clone())
    }
}

fn release_unused(entries: &mut BTreeMap<String, Entry>) -> io::Result<()> {
    let mut retired = Vec::new();
    for (key, entry) in entries.iter() {
        if Arc::strong_count(entry) == 1 && entry.is_unused()? {
            retired.push(key.clone());
        }
    }
    for key in retired {
        entries.remove(&key);
    }
    Ok(())
}

fn read_digest(
    view: &mut VerifiedView<'_>,
    demand: &ReadDemand,
    cancel: &AtomicBool,
    counter: &AtomicU64,
) -> io::Result<(String, u64)> {
    let mut digest = Sha256::new();
    let mut count_total = 0;
    let mut bytes = vec![0; 1024 * 1024];
    loop {
        let count = view.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        let _cpu = super::work_admission::global_admission().acquire(
            demand.priority,
            cancel,
            demand.deadline_unix_ms,
        )?;
        counter.fetch_add(count as u64, Ordering::AcqRel);
        count_total += count as u64;
        digest.update(&bytes[..count]);
    }
    Ok((hex::encode(digest.finalize()), count_total))
}

fn key(
    scope: &SourceReadScope,
    request: &VerificationRequest<'_>,
    attempt: &StructureAttemptRef,
) -> io::Result<String> {
    let identity = VerificationReceiptIdentity {
        scope: scope.fingerprint(),
        generation: scope.generation_identity(),
        target: &request.demand.target_fingerprint,
        ranges: &request.demand.ranges,
        adapter: request.adapter_version,
        policy: request.policy_version,
        verification: request.demand.verification,
        expected: request.expected_sha256,
        attempt,
    }
    .id()
    .map_err(io::Error::other)?;
    match request.selected_plan {
        Some(plan) => domain::structure::canonical_identity_digest(
            "registered-verification-planned-cache-v1",
            &(
                identity,
                domain::structure::NativeReadPlanRef::from_plan(plan).map_err(io::Error::other)?,
            ),
        )
        .map_err(io::Error::other),
        None => Ok(identity),
    }
}

fn lock_error<T>(_: std::sync::PoisonError<T>) -> io::Error {
    io::Error::other("verification lock poisoned")
}
