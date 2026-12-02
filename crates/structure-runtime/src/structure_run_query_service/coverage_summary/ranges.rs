use domain::structure::{
    ByteRange, CoverageContext, EventClock, EventClockBasis, KeyBoundary, NativeKeyRange,
    NativeSequenceRange, RuntimeComponent, VersionBoundary,
};
use transport::dto::{
    StructureByteRangeDto, StructureCoverageClockDto, StructureCoverageContextDto,
    StructureCoverageVersionDto, StructureKeyBoundaryDto, StructureKeyRangeDto,
    StructureRuntimeComponentDto, StructureSequenceRangeDto,
};

pub(super) fn byte(value: &ByteRange) -> StructureByteRangeDto {
    StructureByteRangeDto {
        start: value.start().to_string(),
        length: value.length().to_string(),
    }
}

pub(super) fn version(value: &VersionBoundary) -> StructureCoverageVersionDto {
    StructureCoverageVersionDto {
        adapter_id: value.adapter_id.clone(),
        native_kind: value.native_kind.clone(),
        native_value: value.native_value.clone(),
        witness_sha256: value.witness_sha256.clone(),
    }
}

pub(super) fn context(value: &CoverageContext) -> StructureCoverageContextDto {
    StructureCoverageContextDto {
        view_id: value.view_id.clone(),
        native_namespace: value.native_namespace.clone(),
        version: version(&value.version),
    }
}

fn boundary(value: &KeyBoundary) -> StructureKeyBoundaryDto {
    match value {
        KeyBoundary::UnboundedStart => StructureKeyBoundaryDto::UnboundedStart,
        KeyBoundary::UnboundedEnd => StructureKeyBoundaryDto::UnboundedEnd,
        KeyBoundary::Before {
            native_key,
            sort_key,
        } => StructureKeyBoundaryDto::Before {
            native_key_hex: hex::encode(native_key),
            sort_key_hex: hex::encode(sort_key),
        },
        KeyBoundary::After {
            native_key,
            sort_key,
        } => StructureKeyBoundaryDto::After {
            native_key_hex: hex::encode(native_key),
            sort_key_hex: hex::encode(sort_key),
        },
    }
}

pub(super) fn key(value: &NativeKeyRange) -> StructureKeyRangeDto {
    StructureKeyRangeDto {
        lower: boundary(&value.lower),
        upper: boundary(&value.upper),
    }
}

pub(super) fn sequence(value: &NativeSequenceRange) -> StructureSequenceRangeDto {
    StructureSequenceRangeDto {
        first: value.first.to_string(),
        last_inclusive: value.last_inclusive.to_string(),
    }
}

pub(super) fn clock(value: &EventClock) -> StructureCoverageClockDto {
    let uncertainty_nanoseconds = value.uncertainty_nanoseconds.map(|value| value.to_string());
    match &value.basis {
        EventClockBasis::Utc => StructureCoverageClockDto::Utc {
            uncertainty_nanoseconds,
        },
        EventClockBasis::FixedOffset { seconds } => StructureCoverageClockDto::FixedOffset {
            seconds: seconds.to_string(),
            uncertainty_nanoseconds,
        },
        EventClockBasis::TimezoneUnknown => StructureCoverageClockDto::TimezoneUnknown {
            uncertainty_nanoseconds,
        },
        EventClockBasis::Monotonic { clock_id } => StructureCoverageClockDto::Monotonic {
            clock_id: clock_id.clone(),
            uncertainty_nanoseconds,
        },
    }
}

pub(super) fn component(value: &RuntimeComponent) -> StructureRuntimeComponentDto {
    match value {
        RuntimeComponent::Process { process_id } => StructureRuntimeComponentDto::Process {
            process_id: process_id.clone(),
        },
        RuntimeComponent::MemoryRegion { process_id, range } => {
            StructureRuntimeComponentDto::MemoryRegion {
                process_id: process_id.clone(),
                range: byte(range),
            }
        }
        RuntimeComponent::NativeState {
            native_kind,
            native_id,
        } => StructureRuntimeComponentDto::NativeState {
            native_kind: native_kind.clone(),
            native_id: native_id.clone(),
        },
    }
}
