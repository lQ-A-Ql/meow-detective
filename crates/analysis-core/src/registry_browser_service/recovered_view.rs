use super::{
    companion_logs,
    io::read_snapshot,
    recovery_mapping,
    registry::{RegistryState, MAX_HIVE_BYTES, METADATA_BUDGET},
    RegistryBrowserError,
};
use artifacts_windows::registry::prepare_log_replay;
use artifacts_windows::registry::HiveLog;
use artifacts_windows::registry::HiveView;
use artifacts_windows::registry::LogSlot;
use artifacts_windows::registry::RegistrySnapshot;
use domain::registry_browser::{RegistryLogSlot, RegistryRecovery};
use domain::FileEntry;
use evidence_access::file_service::SourceReadContext;
use sha2::{Digest, Sha256};

const REPLAY_WORK_BYTES: usize = 24 * 1024 * 1024;
pub(super) fn load(
    state: &mut RegistryState,
    context: &mut SourceReadContext<'_>,
    entry: &FileEntry,
    size: usize,
    mut logs: Vec<companion_logs::LogSource>,
) -> Result<(HiveView, RegistryRecovery), RegistryBrowserError> {
    let log_bytes = companion_logs::sizes(context, &mut logs);
    state.reserve(reservation(size, log_bytes))?;
    state.log_reads += companion_logs::load(context, &mut logs)?;
    let prefix =
        evidence_access::file_service::read_file_bytes_for_case(&mut *context, &entry.id, 0, 512)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let inputs: Vec<_> = logs
        .iter()
        .map(|log| HiveLog {
            slot: match log.metadata.slot {
                RegistryLogSlot::Log1 => LogSlot::Log1,
                RegistryLogSlot::Log2 => LogSlot::Log2,
            },
            bytes: log.bytes.as_deref(),
        })
        .collect();
    let plan = prepare_log_replay(&prefix, &inputs, MAX_HIVE_BYTES).map_err(|error| {
        RegistryBrowserError::Recovery(Box::new(recovery_mapping::summary(
            &error.report,
            None,
            None,
            logs.iter().map(|l| l.metadata.clone()).collect(),
        )))
    })?;
    let capacity = plan.required_capacity(size);
    state.reserve(reservation(capacity, log_bytes))?;
    let bytes = read_snapshot(context, &entry.id, size, capacity)?;
    state.reads += 1;
    let base_hash = hex::encode(Sha256::digest(&bytes));
    let recovered = plan.apply(bytes).map_err(|error| {
        RegistryBrowserError::Recovery(Box::new(recovery_mapping::summary(
            &error.report,
            Some(base_hash.clone()),
            None,
            logs.iter().map(|l| l.metadata.clone()).collect(),
        )))
    })?;
    let result_hash = hex::encode(Sha256::digest(&recovered.bytes));
    let summary = recovery_mapping::summary(
        &recovered.report,
        Some(base_hash),
        Some(result_hash),
        logs.into_iter().map(|l| l.metadata).collect(),
    );
    let hive = RegistrySnapshot::from_replayed(recovered).into_view()?;
    Ok((hive, summary))
}
fn reservation(snapshot: usize, log_bytes: usize) -> usize {
    snapshot + snapshot.div_ceil(64) + log_bytes + METADATA_BUDGET + REPLAY_WORK_BYTES
}
