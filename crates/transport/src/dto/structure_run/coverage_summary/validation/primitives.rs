use super::{invalid, validation, DtoResult};
use crate::dto::structure_run::coverage_summary::{
    StructureByteRangeDto, StructureCoverageClockDto, StructureCoverageContextDto,
    StructureCoverageVersionDto, StructureKeyBoundaryDto, StructureKeyRangeDto,
    StructureRuntimeComponentDto, StructureSequenceRangeDto,
};

pub(super) fn decimal(value: &str) -> DtoResult<u64> {
    validation::decimal(value, "coverageSummary")
}

pub(super) fn text(value: &str) -> DtoResult {
    if value.trim().is_empty() {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn digest(value: &str) -> DtoResult {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn version(value: &StructureCoverageVersionDto) -> DtoResult {
    text(&value.adapter_id)?;
    text(&value.native_kind)?;
    text(&value.native_value)?;
    digest(&value.witness_sha256)
}

pub(super) fn context(value: &StructureCoverageContextDto) -> DtoResult {
    text(&value.view_id)?;
    text(&value.native_namespace)?;
    version(&value.version)
}

pub(super) fn byte_range(value: &StructureByteRangeDto) -> DtoResult<(u64, u64)> {
    let start = decimal(&value.start)?;
    let length = decimal(&value.length)?;
    if length == 0 || start.checked_add(length).is_none() {
        return Err(invalid());
    }
    Ok((start, length))
}

pub(super) fn hex(value: &str) -> DtoResult {
    if !value.len().is_multiple_of(2)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn key_range(value: &StructureKeyRangeDto) -> DtoResult {
    for boundary in [&value.lower, &value.upper] {
        if let StructureKeyBoundaryDto::Before {
            native_key_hex,
            sort_key_hex,
        }
        | StructureKeyBoundaryDto::After {
            native_key_hex,
            sort_key_hex,
        } = boundary
        {
            hex(native_key_hex)?;
            hex(sort_key_hex)?;
        }
    }
    Ok(())
}

pub(super) fn sequence(value: &StructureSequenceRangeDto) -> DtoResult {
    if decimal(&value.first)? > decimal(&value.last_inclusive)? {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn ordering(value: &str) -> DtoResult {
    if !matches!(
        value,
        "native_sequence" | "event_time" | "observation_time" | "receipt_time" | "unordered"
    ) {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn clock(value: &StructureCoverageClockDto) -> DtoResult {
    let uncertainty = match value {
        StructureCoverageClockDto::Utc {
            uncertainty_nanoseconds,
        }
        | StructureCoverageClockDto::TimezoneUnknown {
            uncertainty_nanoseconds,
        } => uncertainty_nanoseconds,
        StructureCoverageClockDto::FixedOffset {
            seconds,
            uncertainty_nanoseconds,
        } => {
            let offset: i32 = seconds.parse().map_err(|_| invalid())?;
            if offset.abs_diff(0) >= 86400 || offset.to_string() != *seconds {
                return Err(invalid());
            }
            uncertainty_nanoseconds
        }
        StructureCoverageClockDto::Monotonic {
            clock_id,
            uncertainty_nanoseconds,
        } => {
            text(clock_id)?;
            uncertainty_nanoseconds
        }
    };
    if let Some(value) = uncertainty {
        decimal(value)?;
    }
    Ok(())
}

pub(super) fn component(value: &StructureRuntimeComponentDto) -> DtoResult {
    match value {
        StructureRuntimeComponentDto::Process { process_id } => text(process_id),
        StructureRuntimeComponentDto::MemoryRegion { process_id, range } => {
            text(process_id)?;
            byte_range(range)?;
            Ok(())
        }
        StructureRuntimeComponentDto::NativeState {
            native_kind,
            native_id,
        } => {
            text(native_kind)?;
            text(native_id)
        }
    }
}
