use std::sync::atomic::AtomicBool;

use domain::structure::ByteRange;
use evidence_core::{PartitionWindowReader, SharedReaderFactory};

use super::{datasource_service, CollectionPlanError, ImageFilesystemProbe};

pub(super) fn inspect(
    factory: &SharedReaderFactory,
    windows: &[ByteRange],
    cancel: &AtomicBool,
) -> Result<ImageFilesystemProbe, CollectionPlanError> {
    if windows.is_empty() {
        let mut reader = factory.open_reader_with_cancel(cancel)?;
        return Ok(datasource_service::detect_image_filesystem(&mut reader)?);
    }
    let mut merged = ImageFilesystemProbe {
        gpt_disk_guid: None,
        candidates: vec![],
        partitions: vec![],
        unsupported_volumes: vec![],
        warnings: vec![],
    };
    for window in windows {
        super::check_cancel(cancel)?;
        let mut reader: Box<dyn evidence_core::EvidenceReader> =
            Box::new(PartitionWindowReader::new(
                factory.open_reader_with_cancel(cancel)?,
                window.start(),
                Some(window.length()),
            )?);
        let probe = datasource_service::detect_image_filesystem(&mut reader)?;
        let base = merged.partitions.len();
        for mut partition in probe.partitions {
            translate(*window, &mut partition.offset, partition.length)?;
            partition.index += base;
            merged.partitions.push(partition);
        }
        for mut candidate in probe.candidates {
            let length = candidate
                .length
                .unwrap_or_else(|| window.length().saturating_sub(candidate.offset));
            translate(*window, &mut candidate.offset, length)?;
            candidate.length = Some(length);
            candidate.partition_index = candidate.partition_index.map(|index| index + base);
            merged.candidates.push(candidate);
        }
        merged.unsupported_volumes.extend(probe.unsupported_volumes);
        merged.warnings.extend(probe.warnings);
    }
    Ok(merged)
}

fn translate(window: ByteRange, start: &mut u64, length: u64) -> Result<(), CollectionPlanError> {
    let range = ByteRange::new(*start, length).map_err(|_| CollectionPlanError::MemberMismatch)?;
    range
        .validate(window.length())
        .map_err(|_| CollectionPlanError::MemberMismatch)?;
    *start += window.start();
    Ok(())
}
