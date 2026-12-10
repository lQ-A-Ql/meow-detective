pub(super) fn write_exfat_single_file(path: &std::path::Path, file_name: &str, content: &[u8]) {
    const SECTOR_SIZE: usize = 512;
    const FAT_SECTOR: usize = 24;
    const CLUSTER_HEAP_SECTOR: usize = 32;
    const TOTAL_SECTORS: usize = 1024;
    let mut data = vec![0u8; TOTAL_SECTORS * SECTOR_SIZE];
    let file_clusters = content.len().div_ceil(SECTOR_SIZE).max(1);
    let boot = &mut data[0..SECTOR_SIZE];
    boot[0..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
    boot[3..11].copy_from_slice(b"EXFAT   ");
    boot[72..80].copy_from_slice(&(TOTAL_SECTORS as u64).to_le_bytes());
    boot[80..84].copy_from_slice(&(FAT_SECTOR as u32).to_le_bytes());
    boot[84..88].copy_from_slice(&1u32.to_le_bytes());
    boot[88..92].copy_from_slice(&(CLUSTER_HEAP_SECTOR as u32).to_le_bytes());
    boot[92..96].copy_from_slice(&100u32.to_le_bytes());
    boot[96..100].copy_from_slice(&2u32.to_le_bytes());
    boot[100..104].copy_from_slice(&0x12345678u32.to_le_bytes());
    boot[104..106].copy_from_slice(&0x0100u16.to_le_bytes());
    boot[108] = 9;
    boot[109] = 0;
    boot[110] = 1;
    boot[111] = 0x80;
    boot[112] = 0xFF;
    boot[510..512].copy_from_slice(&0xAA55u16.to_le_bytes());
    let backup = data[..SECTOR_SIZE].to_vec();
    data[12 * SECTOR_SIZE..13 * SECTOR_SIZE].copy_from_slice(&backup);
    write_boot_checksum(&mut data, 0, SECTOR_SIZE);
    write_boot_checksum(&mut data, 12 * SECTOR_SIZE, SECTOR_SIZE);
    let fat = &mut data[FAT_SECTOR * SECTOR_SIZE..(FAT_SECTOR + 1) * SECTOR_SIZE];
    fat[..4].copy_from_slice(&[0xF8, 0xFF, 0xFF, 0xFF]);
    fat[4..8].copy_from_slice(&[0xFF; 4]);
    fat[8..12].copy_from_slice(&[0xFF; 4]);
    for cluster in 3..3 + file_clusters {
        fat[cluster * 4..cluster * 4 + 4].copy_from_slice(&[0xFF; 4]);
    }
    let start = CLUSTER_HEAP_SECTOR * SECTOR_SIZE;
    let root = &mut data[start..start + SECTOR_SIZE];
    root[0] = 0x85;
    root[1] = 0x02;
    root[4..6].copy_from_slice(&0x20u16.to_le_bytes());
    root[32] = 0xC0;
    root[33] = 0x02;
    root[35] = file_name.encode_utf16().count() as u8;
    root[40..48].copy_from_slice(&(content.len() as u64).to_le_bytes());
    root[52..56].copy_from_slice(&3u32.to_le_bytes());
    root[56..64].copy_from_slice(&(content.len() as u64).to_le_bytes());
    root[64] = 0xC1;
    for (index, unit) in file_name.encode_utf16().enumerate() {
        let offset = 66 + index * 2;
        root[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
    }
    data[start + SECTOR_SIZE..start + SECTOR_SIZE + content.len()].copy_from_slice(content);
    std::fs::write(path, data).unwrap();
}

fn write_boot_checksum(data: &mut [u8], region: usize, sector_size: usize) {
    let mut checksum = 0u32;
    for sector in 0..11 {
        for (index, byte) in data
            [region + sector * sector_size..region + (sector + 1) * sector_size]
            .iter()
            .enumerate()
        {
            if sector == 0 && matches!(index, 106 | 107 | 112) {
                continue;
            }
            checksum = checksum.rotate_right(1).wrapping_add(u32::from(*byte));
        }
    }
    for value in data[region + 11 * sector_size..region + 12 * sector_size]
        .as_chunks_mut::<4>()
        .0
    {
        value.copy_from_slice(&checksum.to_le_bytes());
    }
}
