use super::super::{error::ParallelEnumError, partition_work::PartitionWork};
use evidence_access::structure_access::open_e01_reader;
use evidence_core::{EvidenceReader, LocalDiskReader, RawImageReader};

pub(in crate::parallel_enum) fn open_partition_evidence_reader(
    partition: &PartitionWork,
) -> Result<Box<dyn EvidenceReader>, ParallelEnumError> {
    if let Some(factory) = &partition.reader_factory {
        return factory.open_reader().map_err(ParallelEnumError::Io);
    }
    if partition.source_kind == domain::DataSourceKind::E01 {
        return open_e01_reader(&partition.source_path).map_err(ParallelEnumError::Io);
    }
    if partition.source_kind == domain::DataSourceKind::LocalDisk {
        return Ok(Box::new(
            LocalDiskReader::open(&partition.source_path).map_err(ParallelEnumError::Io)?,
        ));
    }
    Ok(Box::new(
        RawImageReader::open(&partition.source_path).map_err(ParallelEnumError::Io)?,
    ))
}
