use artifacts_windows::registry::LogDisposition;
use artifacts_windows::registry::LogFormat;
use artifacts_windows::registry::LogReplayReport;
use artifacts_windows::registry::LogSlot;
use artifacts_windows::registry::RecoveryState;
use domain::registry_browser::*;

pub(super) fn summary(
    report: &LogReplayReport,
    base_sha256: Option<String>,
    result_sha256: Option<String>,
    mut logs: Vec<RegistryLogProvenance>,
) -> RegistryRecovery {
    for item in &report.logs {
        let slot = match item.slot {
            LogSlot::Log1 => RegistryLogSlot::Log1,
            LogSlot::Log2 => RegistryLogSlot::Log2,
        };
        let Some(log) = logs.iter_mut().find(|l| l.slot == slot) else {
            continue;
        };
        if matches!(
            log.status,
            RegistryLogStatus::Missing
                | RegistryLogStatus::Ambiguous
                | RegistryLogStatus::Locked
                | RegistryLogStatus::TooLarge
                | RegistryLogStatus::Unavailable
        ) {
            continue;
        }
        log.status = match item.disposition {
            LogDisposition::Applied => RegistryLogStatus::Applied,
            LogDisposition::NotNeeded => RegistryLogStatus::NotNeeded,
            LogDisposition::Stale => RegistryLogStatus::Stale,
            LogDisposition::Invalid => RegistryLogStatus::Invalid,
            LogDisposition::Unavailable => RegistryLogStatus::Unavailable,
            LogDisposition::Duplicate => RegistryLogStatus::Duplicate,
            LogDisposition::NotSelected => RegistryLogStatus::NotSelected,
        };
        log.format = item.format.map(|f| match f {
            LogFormat::Hvle => RegistryLogFormat::Hvle,
            LogFormat::Dirt => RegistryLogFormat::Dirt,
        });
        log.first_sequence = item.first_sequence;
        log.last_sequence = item.last_sequence;
        log.applied_entries = item.applied_entries;
        log.applied_pages = item.applied_pages;
        log.diagnostic_code = item.diagnostic.map(|e| e.code().into());
    }
    let limited = logs.iter().any(|l| {
        matches!(
            l.status,
            RegistryLogStatus::Ambiguous
                | RegistryLogStatus::Locked
                | RegistryLogStatus::TooLarge
                | RegistryLogStatus::Unavailable
        )
    });
    RegistryRecovery {
        status: match report.state {
            RecoveryState::NotNeeded => RegistryRecoveryStatus::NotNeeded,
            RecoveryState::Recovered if limited => RegistryRecoveryStatus::Partial,
            RecoveryState::Recovered => RegistryRecoveryStatus::Recovered,
            RecoveryState::Partial => RegistryRecoveryStatus::Partial,
            RecoveryState::Failed => RegistryRecoveryStatus::Failed,
        },
        base_sha256,
        result_sha256,
        base_primary_sequence: report.base_primary,
        base_secondary_sequence: report.base_secondary,
        base_checksum_valid: report.base_checksum_valid,
        result_sequence: report.result_sequence,
        applied_entries: report.applied_entries,
        applied_pages: report.applied_pages,
        logs,
        diagnostic_codes: report.diagnostics.iter().map(|e| e.code().into()).collect(),
    }
}
