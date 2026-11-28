use super::DiscoveredPv;
use crate::error::{LvmError, Result};
use crate::metadata::PvMeta;

pub(super) struct ResolvedPvMapping {
    pub(super) name: String,
    pub(super) start_offset: u64,
    pub(super) data_offset: u64,
    pub(super) data_size: u64,
}

pub(super) fn resolve_pv_mapping(
    pv_meta: &PvMeta,
    matched: &DiscoveredPv,
) -> Result<ResolvedPvMapping> {
    let pe_start_bytes = pv_meta
        .pe_start
        .checked_mul(512)
        .ok_or_else(|| metadata_error(format!("PV '{}' pe_start overflows bytes", pv_meta.name)))?;
    let data_area = matched.label.data_areas.first().ok_or_else(|| {
        metadata_error(format!(
            "PV '{}' ({}) has no data area descriptor",
            pv_meta.name, pv_meta.uuid
        ))
    })?;
    if data_area.offset != pe_start_bytes {
        return Err(metadata_error(format!(
            "PV '{}' ({}) data area mismatch: label offset {} but metadata pe_start {} sectors = {} bytes",
            pv_meta.name, pv_meta.uuid, data_area.offset, pv_meta.pe_start, pe_start_bytes
        )));
    }
    let data_offset = matched
        .pv_offset
        .checked_add(data_area.offset)
        .ok_or_else(|| {
            metadata_error(format!("PV '{}' data offset overflows bytes", pv_meta.name))
        })?;
    let data_size = if data_area.size == 0 {
        matched
            .label
            .pv_size
            .checked_sub(data_area.offset)
            .ok_or_else(|| {
                metadata_error(format!(
                    "PV '{}' data area offset {} exceeds PV size {}",
                    pv_meta.name, data_area.offset, matched.label.pv_size
                ))
            })?
    } else {
        data_area.size
    };
    let data_end = data_area
        .offset
        .checked_add(data_size)
        .ok_or_else(|| metadata_error(format!("PV '{}' data area end overflows", pv_meta.name)))?;
    if data_end > matched.label.pv_size {
        return Err(metadata_error(format!(
            "PV '{}' data area range offset={} size={} exceeds PV size {}",
            pv_meta.name, data_area.offset, data_size, matched.label.pv_size
        )));
    }
    data_offset.checked_add(data_size).ok_or_else(|| {
        metadata_error(format!(
            "PV '{}' absolute data area end overflows",
            pv_meta.name
        ))
    })?;
    Ok(ResolvedPvMapping {
        name: pv_meta.name.clone(),
        start_offset: matched.pv_offset,
        data_offset,
        data_size,
    })
}

fn metadata_error(message: String) -> LvmError {
    LvmError::MetadataParseError { line: 0, message }
}
