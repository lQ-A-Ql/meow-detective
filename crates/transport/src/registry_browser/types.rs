use crate::proto::meow::registry::browser::v1 as wire;
use crate::CommandError;
use domain::registry_browser as model;

fn hive_view(value: model::RegistryHiveView) -> wire::HiveView {
    match value {
        model::RegistryHiveView::Base => wire::HiveView::Base,
        model::RegistryHiveView::Recovered => wire::HiveView::Recovered,
    }
}

fn hive_read_state(value: model::RegistryHiveReadState) -> wire::HiveReadState {
    match value {
        model::RegistryHiveReadState::Candidate => wire::HiveReadState::Candidate,
        model::RegistryHiveReadState::Readable => wire::HiveReadState::Readable,
        model::RegistryHiveReadState::Locked => wire::HiveReadState::Locked,
        model::RegistryHiveReadState::Unsupported => wire::HiveReadState::Unsupported,
        model::RegistryHiveReadState::Corrupt => wire::HiveReadState::Corrupt,
    }
}

fn item_read_state(value: model::RegistryItemReadState) -> wire::ItemReadState {
    match value {
        model::RegistryItemReadState::Readable => wire::ItemReadState::Readable,
        model::RegistryItemReadState::Deferred => wire::ItemReadState::Deferred,
        model::RegistryItemReadState::Unsupported => wire::ItemReadState::Unsupported,
        model::RegistryItemReadState::Corrupt => wire::ItemReadState::Corrupt,
    }
}

fn overlay(value: model::RegistryOverlaySource) -> wire::OverlaySource {
    match value {
        model::RegistryOverlaySource::Base => wire::OverlaySource::Base,
        model::RegistryOverlaySource::Recovered => wire::OverlaySource::Recovered,
        model::RegistryOverlaySource::Merged => wire::OverlaySource::Merged,
    }
}

fn coverage_status(value: model::RegistryBrowserCoverageStatus) -> wire::CoverageStatus {
    match value {
        model::RegistryBrowserCoverageStatus::Complete => wire::CoverageStatus::Complete,
        model::RegistryBrowserCoverageStatus::Partial => wire::CoverageStatus::Partial,
    }
}

fn recovery_status(value: model::RegistryRecoveryStatus) -> wire::RecoveryStatus {
    match value {
        model::RegistryRecoveryStatus::NotNeeded => wire::RecoveryStatus::NotNeeded,
        model::RegistryRecoveryStatus::Recovered => wire::RecoveryStatus::Recovered,
        model::RegistryRecoveryStatus::Partial => wire::RecoveryStatus::Partial,
        model::RegistryRecoveryStatus::Failed => wire::RecoveryStatus::Failed,
    }
}

fn log_slot(value: model::RegistryLogSlot) -> wire::LogSlot {
    match value {
        model::RegistryLogSlot::Log1 => wire::LogSlot::Log1,
        model::RegistryLogSlot::Log2 => wire::LogSlot::Log2,
    }
}

fn log_format(value: model::RegistryLogFormat) -> wire::LogFormat {
    match value {
        model::RegistryLogFormat::Hvle => wire::LogFormat::Hvle,
        model::RegistryLogFormat::Dirt => wire::LogFormat::Dirt,
    }
}

fn log_status(value: model::RegistryLogStatus) -> wire::LogStatus {
    match value {
        model::RegistryLogStatus::Applied => wire::LogStatus::Applied,
        model::RegistryLogStatus::NotNeeded => wire::LogStatus::NotNeeded,
        model::RegistryLogStatus::Stale => wire::LogStatus::Stale,
        model::RegistryLogStatus::Invalid => wire::LogStatus::Invalid,
        model::RegistryLogStatus::Unavailable => wire::LogStatus::Unavailable,
        model::RegistryLogStatus::Duplicate => wire::LogStatus::Duplicate,
        model::RegistryLogStatus::NotSelected => wire::LogStatus::NotSelected,
        model::RegistryLogStatus::Missing => wire::LogStatus::Missing,
        model::RegistryLogStatus::Ambiguous => wire::LogStatus::Ambiguous,
        model::RegistryLogStatus::Locked => wire::LogStatus::Locked,
        model::RegistryLogStatus::TooLarge => wire::LogStatus::TooLarge,
    }
}

fn decode_status(value: model::RegistryValueDecodeStatus) -> wire::ValueDecodeStatus {
    match value {
        model::RegistryValueDecodeStatus::Decoded => wire::ValueDecodeStatus::Decoded,
        model::RegistryValueDecodeStatus::RawOnly => wire::ValueDecodeStatus::RawOnly,
        model::RegistryValueDecodeStatus::Partial => wire::ValueDecodeStatus::Partial,
    }
}

fn revision(
    value: domain::structure::SourceRevisionRef,
) -> crate::proto::meow::common::v1::SourceRevisionRef {
    crate::proto::meow::common::v1::SourceRevisionRef {
        case_id: value.case_id,
        source_id: value.source_id,
        revision: value.revision,
    }
}

pub(super) fn browser_source(value: model::RegistryBrowserSource) -> wire::BrowserSource {
    wire::BrowserSource {
        case_id: value.case_id,
        data_source_id: value.data_source_id,
        file_id: value.file_id,
        source_revision: Some(revision(value.source_revision)),
        input_fingerprint: value.input_fingerprint,
        view: hive_view(value.view) as i32,
    }
}

pub(super) fn coverage(value: model::RegistryBrowserCoverage) -> wire::Coverage {
    wire::Coverage {
        declared_count: value.declared_count,
        returned_count: value.returned_count,
        skipped_count: value.skipped_count,
        status: coverage_status(value.status) as i32,
    }
}

pub(super) fn diagnostic(value: model::RegistryBrowserDiagnostic) -> wire::Diagnostic {
    wire::Diagnostic {
        code: value.code,
        recoverable: value.recoverable,
        item_id: value.item_id,
    }
}

pub(super) fn hive(
    value: model::RegistryHiveDescriptor,
) -> Result<wire::HiveDescriptor, CommandError> {
    Ok(wire::HiveDescriptor {
        file_ref: Some(
            crate::evidence_reference::to_proto(&value.file_ref)
                .map_err(CommandError::from_typed_service_error)?,
        ),
        file_id: value.file_id,
        data_source_id: value.data_source_id,
        name: value.name,
        evidence_path: value.evidence_path,
        byte_length: value.byte_length,
        read_state: hive_read_state(value.read_state) as i32,
        partition_index: value.partition_index,
        profile_label: value.profile_label,
    })
}

pub fn key(value: model::RegistryKeyMetadata) -> wire::KeyMetadata {
    wire::KeyMetadata {
        key_id: value.key_id,
        path: value.path,
        name: value.name,
        cell_offset: value.cell_offset,
        subkey_count: value.subkey_count,
        value_count: value.value_count,
        read_state: item_read_state(value.read_state) as i32,
        overlay_source: overlay(value.overlay_source) as i32,
        last_write_filetime: value.last_write_filetime,
    }
}

pub(super) fn value_metadata(value: model::RegistryValueMetadata) -> wire::ValueMetadata {
    wire::ValueMetadata {
        value_id: value.value_id,
        name: value.name,
        type_code: value.type_code,
        type_name: value.type_name,
        byte_length: value.byte_length,
        preview: value.preview,
        cell_offset: value.cell_offset,
        read_state: item_read_state(value.read_state) as i32,
        overlay_source: overlay(value.overlay_source) as i32,
        data_overlay_source: overlay(value.data_overlay_source) as i32,
    }
}

pub(super) fn log(value: model::RegistryLogProvenance) -> wire::LogProvenance {
    wire::LogProvenance {
        slot: log_slot(value.slot) as i32,
        status: log_status(value.status) as i32,
        applied_entries: value.applied_entries,
        applied_pages: value.applied_pages,
        file_id: value.file_id,
        evidence_path: value.evidence_path,
        byte_length: value.byte_length,
        sha256: value.sha256,
        format: value.format.map(|value| log_format(value) as i32),
        first_sequence: value.first_sequence,
        last_sequence: value.last_sequence,
        diagnostic_code: value.diagnostic_code,
    }
}

pub(super) fn recovery(value: model::RegistryRecovery) -> wire::Recovery {
    wire::Recovery {
        status: recovery_status(value.status) as i32,
        base_sha256: value.base_sha256,
        base_primary_sequence: value.base_primary_sequence,
        base_secondary_sequence: value.base_secondary_sequence,
        base_checksum_valid: value.base_checksum_valid,
        applied_entries: value.applied_entries,
        applied_pages: value.applied_pages,
        logs: value.logs.into_iter().map(log).collect(),
        diagnostic_codes: value.diagnostic_codes,
        result_sha256: value.result_sha256,
        result_sequence: value.result_sequence,
    }
}

pub fn hive_page(value: model::RegistryHivePage) -> Result<wire::HivePage, CommandError> {
    Ok(wire::HivePage {
        source_revision: Some(revision(value.source_revision)),
        input_fingerprint: value.input_fingerprint,
        hives: value
            .hives
            .into_iter()
            .map(hive)
            .collect::<Result<_, _>>()?,
        coverage: Some(coverage(value.coverage)),
        diagnostics: value.diagnostics.into_iter().map(diagnostic).collect(),
        next_cursor: value.next_cursor,
    })
}

pub fn session(value: model::RegistryHiveSession) -> Result<wire::HiveSession, CommandError> {
    Ok(wire::HiveSession {
        file_ref: Some(
            crate::evidence_reference::to_proto(&value.file_ref)
                .map_err(CommandError::from_typed_service_error)?,
        ),
        session_id: value.session_id,
        source: Some(browser_source(value.source)),
        hive: Some(hive(value.hive)?),
        root_key: Some(key(value.root_key)),
        expires_at: value.expires_at,
        diagnostics: value.diagnostics.into_iter().map(diagnostic).collect(),
        recovery: value.recovery.map(recovery),
    })
}

pub fn key_page(value: model::RegistrySubkeyPage) -> wire::KeyPage {
    wire::KeyPage {
        keys: value.keys.into_iter().map(key).collect(),
        coverage: Some(coverage(value.coverage)),
        diagnostics: value.diagnostics.into_iter().map(diagnostic).collect(),
        next_cursor: value.next_cursor,
    }
}

pub fn value_page(value: model::RegistryValuePage) -> wire::ValuePage {
    wire::ValuePage {
        values: value.values.into_iter().map(value_metadata).collect(),
        coverage: Some(coverage(value.coverage)),
        diagnostics: value.diagnostics.into_iter().map(diagnostic).collect(),
        next_cursor: value.next_cursor,
    }
}

pub fn value_range(value: model::RegistryValueRange) -> wire::ValueRange {
    wire::ValueRange {
        value_id: value.value_id,
        offset: value.offset,
        total_length: value.total_length,
        bytes: value.bytes,
        eof: value.eof,
        decode_status: decode_status(value.decode_status) as i32,
        overlay_source: overlay(value.overlay_source) as i32,
        diagnostics: value.diagnostics.into_iter().map(diagnostic).collect(),
        decoded_text: value.decoded_text,
    }
}

pub(super) fn search_hit(value: model::RegistrySearchHit) -> wire::SearchHit {
    wire::SearchHit {
        kind: value.kind,
        path: value.path,
        name: value.name,
        cell_offset: value.cell_offset,
        matched_field: value.matched_field,
        preview: value.preview,
        key_cell_offset: value.key_cell_offset,
        value_index: value.value_index,
        data_offset: value.data_offset,
        overlay_source: overlay(value.overlay_source) as i32,
        data_overlay_source: overlay(value.data_overlay_source) as i32,
    }
}

pub(super) fn search_page(value: model::RegistrySearchPage) -> wire::SearchPage {
    wire::SearchPage {
        hits: value.hits.into_iter().map(search_hit).collect(),
        scanned_keys: value.scanned_keys,
        scanned_values: value.scanned_values,
        skipped_count: value.skipped_count,
        truncated: value.truncated,
        total_matches: value.total_matches,
        complete: value.complete,
    }
}

pub(super) fn search_location(value: model::RegistrySearchLocation) -> wire::SearchLocation {
    wire::SearchLocation {
        key: Some(key(value.key)),
        value: value.value.map(value_metadata),
        values_cursor: value.values_cursor,
    }
}
