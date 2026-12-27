pub const SYNTHETIC_PV_SIZE: u64 = 2_097_152;
const SYNTHETIC_DATA_AREA_START: u64 = 2560;
pub const SYNTHETIC_LV_MARKER_OFFSET: usize = SYNTHETIC_DATA_AREA_START as usize;

pub fn build_synthetic_lvm_pv_with_metadata(pv_uuid: &str, metadata_text: &str) -> Vec<u8> {
    let mut pv = vec![0u8; SYNTHETIC_PV_SIZE as usize];
    write_synthetic_lvm_label(&mut pv, pv_uuid);
    write_synthetic_lvm_metadata(&mut pv, metadata_text);
    let marker_offset = SYNTHETIC_LV_MARKER_OFFSET + 1024 + 0x38;
    pv[marker_offset..marker_offset + 2].copy_from_slice(&0xEF53u16.to_le_bytes());
    pv
}

fn write_synthetic_lvm_label(pv: &mut [u8], pv_uuid: &str) {
    let sec = &mut pv[512..1024];
    sec[0..8].copy_from_slice(b"LABELONE");
    sec[8..16].copy_from_slice(&1u64.to_le_bytes());
    sec[20..24].copy_from_slice(&32u32.to_le_bytes());
    sec[24..32].copy_from_slice(b"LVM2 001");
    sec[32..64].copy_from_slice(format!("{:32}", pv_uuid).as_bytes());
    sec[64..72].copy_from_slice(&SYNTHETIC_PV_SIZE.to_le_bytes());
    sec[72..80].copy_from_slice(&SYNTHETIC_DATA_AREA_START.to_le_bytes());
    sec[80..88].copy_from_slice(&(SYNTHETIC_PV_SIZE - SYNTHETIC_DATA_AREA_START).to_le_bytes());
    sec[104..112].copy_from_slice(&1024u64.to_le_bytes());
    sec[112..120].copy_from_slice(&(4 * 512u64).to_le_bytes());

    let crc = fs_lvm::lvm_crc32(&sec[20..512]);
    sec[16..20].copy_from_slice(&crc.to_le_bytes());
}

fn write_synthetic_lvm_metadata(pv: &mut [u8], metadata_text: &str) {
    let text_bytes = metadata_text.as_bytes();
    let text_offset = 1536usize;
    let text_end = text_offset + text_bytes.len();
    assert!(text_end <= pv.len());
    pv[text_offset..text_end].copy_from_slice(text_bytes);
    let mda = &mut pv[1024..1536];
    mda[4..20].copy_from_slice(b" LVM2 x[5A%r0N*>");
    mda[20..24].copy_from_slice(&1u32.to_le_bytes());
    mda[24..32].copy_from_slice(&1024u64.to_le_bytes());
    mda[32..40].copy_from_slice(&1536u64.to_le_bytes());
    mda[40..48].copy_from_slice(&512u64.to_le_bytes());
    mda[48..56].copy_from_slice(&(text_bytes.len() as u64).to_le_bytes());
    mda[56..60].copy_from_slice(&fs_lvm::lvm_crc32(text_bytes).to_le_bytes());
    let mda_crc = fs_lvm::lvm_crc32(&mda[4..512]);
    mda[0..4].copy_from_slice(&mda_crc.to_le_bytes());
}
