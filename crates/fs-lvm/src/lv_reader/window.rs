use std::io;

use crate::read_plan::{
    NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits,
    NativeLvReadTarget,
};
use crate::{LvReader, LvmError, LvmPoolPlan};

/// Native linear, striped and nested data ranges have 512-byte boundaries.
const NATIVE_SECTOR_BYTES: u64 = 512;

pub(super) struct ReadWindow {
    plan: Option<NativeLvReadPlan>,
}

pub(super) enum ReadPiece {
    Physical {
        pv_index: usize,
        start: u64,
        length: usize,
    },
    Zero {
        length: usize,
    },
}

impl ReadPiece {
    pub(super) fn length(&self) -> usize {
        match self {
            Self::Physical { length, .. } | Self::Zero { length } => *length,
        }
    }
}

impl ReadWindow {
    pub(super) fn empty() -> Self {
        Self { plan: None }
    }

    pub(super) fn plan(&self) -> Option<&NativeLvReadPlan> {
        self.plan.as_ref()
    }

    pub(super) fn ensure(
        &mut self,
        metadata: &LvmPoolPlan,
        index: usize,
        position: u64,
        size: u64,
        limits: NativeLvReadPlanLimits,
    ) -> io::Result<()> {
        if let Some(plan) = &self.plan {
            let end = plan.requested.end().map_err(plan_io_error)?;
            if position >= plan.requested.start && position < end {
                return Ok(());
            }
        }
        self.plan = None;
        let requested = window_range(position, size, limits).map_err(plan_io_error)?;
        let plan = metadata
            .plan_volume_read_with_limits(index, requested, limits)
            .map_err(plan_io_error)?;
        self.plan = Some(plan);
        Ok(())
    }

    pub(super) fn select(&self, position: u64, output_length: usize) -> io::Result<ReadPiece> {
        let plan = self
            .plan
            .as_ref()
            .ok_or_else(|| invalid("native LV window is absent"))?;
        let index = plan
            .spans
            .partition_point(|span| span.logical_range.start <= position)
            .checked_sub(1)
            .ok_or_else(|| invalid("native LV window does not cover this byte"))?;
        let span = &plan.spans[index];
        let end = span.logical_range.end().map_err(plan_io_error)?;
        if position >= end {
            return Err(invalid("native LV window contains an uncovered range"));
        }
        let available =
            usize::try_from(end - position).map_err(|_| invalid("LV span exceeds host size"))?;
        let length = output_length.min(available);
        if length == 0 {
            return Err(invalid("native LV read cannot advance"));
        }
        match &span.target {
            NativeLvReadTarget::PhysicalVolume {
                pv_index,
                source_range,
                ..
            } => {
                if source_range.length != span.logical_range.length {
                    return Err(invalid("native LV physical and logical lengths differ"));
                }
                let start = source_range
                    .start
                    .checked_add(position - span.logical_range.start)
                    .ok_or_else(|| invalid("native LV physical position overflows"))?;
                Ok(ReadPiece::Physical {
                    pv_index: *pv_index,
                    start,
                    length,
                })
            }
            NativeLvReadTarget::Zero { .. } => Ok(ReadPiece::Zero { length }),
        }
    }
}

fn window_range(
    position: u64,
    size: u64,
    limits: NativeLvReadPlanLimits,
) -> Result<NativeLvRange, NativeLvReadPlanError> {
    limits.validate()?;
    let available = size
        .checked_sub(position)
        .ok_or(NativeLvReadPlanError::OutOfBounds)?;
    let needed_sectors = LvReader::MAX_WINDOW_BYTES / NATIVE_SECTOR_BYTES + 1;
    let span_limit =
        u64::try_from(limits.max_spans).map_err(|_| NativeLvReadPlanError::SpanLimit)?;
    let maximum =
        span_limit.min(needed_sectors) * NATIVE_SECTOR_BYTES - position % NATIVE_SECTOR_BYTES;
    NativeLvRange::new(
        position,
        available.min(maximum).min(LvReader::MAX_WINDOW_BYTES),
    )
}

pub(super) fn mapping_error(error: NativeLvReadPlanError, lv_name: &str) -> LvmError {
    match error {
        NativeLvReadPlanError::Native(error) => error,
        NativeLvReadPlanError::TraversalLimit => LvmError::MappingTraversalLimit,
        NativeLvReadPlanError::SpanLimit => LvmError::MappingSpanLimit,
        NativeLvReadPlanError::Unsupported { feature, .. } => LvmError::UnsupportedSegment {
            lv_name: lv_name.into(),
            seg_type: feature,
        },
        NativeLvReadPlanError::ThinMetadataRequired
        | NativeLvReadPlanError::MetadataReadRequired { .. } => LvmError::UnsupportedSegment {
            lv_name: lv_name.into(),
            seg_type: "thin mapping requires admitted metadata".into(),
        },
        error => LvmError::MetadataParseError {
            line: 0,
            message: error.to_string(),
        },
    }
}

fn plan_io_error(error: NativeLvReadPlanError) -> io::Error {
    let kind = match &error {
        NativeLvReadPlanError::TraversalLimit | NativeLvReadPlanError::SpanLimit => {
            io::ErrorKind::OutOfMemory
        }
        NativeLvReadPlanError::Unsupported { .. }
        | NativeLvReadPlanError::ThinMetadataRequired
        | NativeLvReadPlanError::MetadataReadRequired { .. } => io::ErrorKind::Unsupported,
        NativeLvReadPlanError::InvalidLimits => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::InvalidData,
    };
    match error {
        NativeLvReadPlanError::Native(LvmError::Io(error)) => error,
        error => io::Error::new(kind, error),
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
#[path = "../../tests/unit/lv_reader_window.rs"]
mod tests;
