use super::{access::metadata_error, ThinMetadata};
use crate::{error::Result, LvmError};

pub(crate) struct ThinMappingWindow {
    pub length: u64,
    pub data_offset: Option<u64>,
}

pub(crate) fn validate_device(
    metadata: &ThinMetadata,
    total_size: u64,
    device_id: u64,
) -> Result<u64> {
    metadata.validate_read_scope()?;
    let block_size = metadata.data_block_size_bytes()?;
    if block_size == 0 {
        return Err(metadata_error(
            "thin data block size resolved to zero bytes".into(),
        ));
    }
    let detail = metadata.device_detail(device_id)?.ok_or_else(|| {
        metadata_error(format!(
            "thin metadata has no device detail record for device_id {device_id}"
        ))
    })?;
    if detail.transaction_id > metadata.superblock().transaction_id {
        return Err(LvmError::ThinDeviceTransaction {
            device_id,
            actual: detail.transaction_id,
            maximum: metadata.superblock().transaction_id,
        });
    }
    let logical_blocks = total_size.div_ceil(block_size);
    if detail.mapped_blocks > logical_blocks {
        return Err(LvmError::ThinDeviceCapacity {
            device_id,
            mapped_blocks: detail.mapped_blocks,
            logical_blocks,
        });
    }
    metadata.validate_device_capacity(device_id, logical_blocks)?;
    metadata.validate_read_scope()?;
    Ok(block_size)
}

pub(crate) fn map_window(
    metadata: &ThinMetadata,
    device_id: u64,
    total_size: u64,
    data_size: u64,
    logical_offset: u64,
    requested_length: u64,
) -> Result<ThinMappingWindow> {
    metadata.validate_read_scope()?;
    let block_size = metadata.data_block_size_bytes()?;
    if logical_offset > total_size || block_size == 0 {
        return Err(metadata_error(
            "thin logical range exceeds its volume".into(),
        ));
    }
    let offset_in_block = logical_offset % block_size;
    let length = requested_length
        .min(total_size - logical_offset)
        .min(block_size - offset_in_block);
    if length == 0 {
        return Ok(ThinMappingWindow {
            length,
            data_offset: None,
        });
    }
    let mapping = metadata.lookup_data_block(device_id, logical_offset / block_size)?;
    metadata.validate_read_scope()?;
    let data_offset = mapping
        .map(|mapping| {
            let start = mapping
                .block
                .checked_mul(block_size)
                .ok_or_else(|| metadata_error("thin data block offset overflows".into()))?;
            let end = start
                .checked_add(block_size)
                .ok_or_else(|| metadata_error("thin data block end overflows".into()))?;
            if end > data_size {
                return Err(metadata_error(
                    "thin mapping exceeds data device capacity".into(),
                ));
            }
            start
                .checked_add(offset_in_block)
                .ok_or_else(|| metadata_error("thin data window offset overflows".into()))
        })
        .transpose()?;
    Ok(ThinMappingWindow {
        length,
        data_offset,
    })
}
