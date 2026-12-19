use crate::types::{FatReader, FatType};
use evidence_core::filesystem::{
    fs_node_with_attributes, is_special_directory_name, node_with_parent_path, path_components,
    push_catalog_node, CatalogBuffer, CatalogMemory, CatalogScratch, FsNode,
};
use std::io::{self, Read, Seek, SeekFrom};

type DirectoryEntry = (String, u32, bool, u64);

impl FatReader {
    pub(crate) fn read_directory_data(
        &self,
        cluster: u32,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<CatalogBuffer<u8>> {
        if cluster != 0 || self.fat_type == FatType::Fat32 {
            let start = if cluster == 0 {
                self.root_cluster
            } else {
                cluster
            };
            let (data, charge) = self.read_cluster_chain(start, memory)?;
            return Ok(CatalogBuffer::new(data, charge));
        }

        let offset = self.volume_offset
            + (self.reserved_sectors as u64 + self.fat_count as u64 * self.sectors_per_fat as u64)
                * self.bytes_per_sector as u64;
        let mut charge = CatalogScratch::default();
        let mut data = Vec::new();
        let len = self.root_entries as usize * 32;
        charge.reserve_vec(memory, &mut data, len)?;
        data.resize(len, 0);
        let mut reader = self.reader.borrow_mut();
        reader.seek(SeekFrom::Start(offset))?;
        reader.read_exact(&mut data)?;
        Ok(CatalogBuffer::new(data, charge))
    }

    pub(crate) fn resolve_path_cluster(&self, path: &str) -> io::Result<Option<(u32, bool, u64)>> {
        self.resolve_path_cluster_with_memory(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn resolve_path_cluster_with_memory(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Option<(u32, bool, u64)>> {
        let components = path_components(path);
        if components.is_empty() {
            return Ok(Some((0, true, 0)));
        }

        let mut current_cluster = 0;
        for component in &components[..components.len() - 1] {
            let data = self.read_directory_data(current_cluster, memory)?;
            match find_entry_in_data(&data, component) {
                Some((_, cluster, true, _)) => current_cluster = cluster,
                _ => return Ok(None),
            }
        }

        let data = self.read_directory_data(current_cluster, memory)?;
        Ok(components
            .last()
            .and_then(|name| find_entry_in_data(&data, name))
            .map(|(_, cluster, is_dir, size)| (cluster, is_dir, size)))
    }

    pub(crate) fn parse_directory_entries(
        data: &[u8],
        parent_path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Vec<FsNode>> {
        let mut nodes = Vec::new();
        let mut long_name = LongName::default();

        for entry in data.as_chunks::<32>().0 {
            if entry[0] == 0x00 {
                break;
            }
            if entry[0] == 0xE5 {
                long_name.slots = 0;
                long_name.next = 0;
                continue;
            }
            if entry[11] == 0x0F {
                long_name.push(entry);
                continue;
            }

            let name = long_name.take(entry);
            if name.is_empty() || is_special_directory_name(&name) {
                continue;
            }
            let attributes = entry[11];
            let size = u32::from_le_bytes(entry[28..32].try_into().unwrap_or([0; 4])) as u64;
            let mut node = fs_node_with_attributes(
                name,
                attributes & 0x10 != 0,
                size,
                attributes & 0x02 != 0,
                attributes & 0x04 != 0,
                false,
                None,
                None,
                None,
            );
            node.read_only = attributes & 0x01 != 0;
            node.archive = attributes & 0x20 != 0;
            push_catalog_node(
                &mut nodes,
                node_with_parent_path(node, parent_path),
                &mut |bytes| memory.retain(bytes),
            )?;
        }

        Ok(nodes)
    }
}

fn find_entry_in_data(data: &[u8], target: &str) -> Option<DirectoryEntry> {
    let target_lower = target.to_lowercase();
    let mut long_name = LongName::default();
    for entry in data.as_chunks::<32>().0 {
        if entry[0] == 0x00 {
            break;
        }
        if entry[0] == 0xE5 {
            long_name.slots = 0;
            long_name.next = 0;
            continue;
        }
        if entry[11] == 0x0F {
            long_name.push(entry);
            continue;
        }

        let name = long_name.take(entry);
        if name.to_lowercase() == target_lower {
            let cluster = u16::from_le_bytes([entry[26], entry[27]]) as u32
                | ((u16::from_le_bytes([entry[20], entry[21]]) as u32) << 16);
            let size = u32::from_le_bytes(entry[28..32].try_into().unwrap_or([0; 4])) as u64;
            return Some((name, cluster, entry[11] & 0x10 != 0, size));
        }
    }
    None
}

const LFN_SLOT_UNITS: usize = 13;
const LFN_MAX_UNITS: usize = 255;
const LFN_MAX_SLOTS: usize = LFN_MAX_UNITS.div_ceil(LFN_SLOT_UNITS);

struct LongName {
    units: [u16; LFN_MAX_SLOTS * LFN_SLOT_UNITS],
    slots: usize,
    next: usize,
    checksum: u8,
}

impl Default for LongName {
    fn default() -> Self {
        Self {
            units: [0; LFN_MAX_SLOTS * LFN_SLOT_UNITS],
            slots: 0,
            next: 0,
            checksum: 0,
        }
    }
}

impl LongName {
    fn push(&mut self, entry: &[u8]) {
        let slot = usize::from(entry[0] & 0x3f);
        if slot == 0 || slot > LFN_MAX_SLOTS {
            self.slots = 0;
            self.next = 0;
            return;
        }
        if entry[0] & 0x40 != 0 {
            self.slots = slot;
            self.next = slot;
            self.checksum = entry[13];
        }
        if self.next != slot || self.checksum != entry[13] {
            self.slots = 0;
            self.next = 0;
            return;
        }
        let start = (slot - 1) * LFN_SLOT_UNITS;
        let units = [&entry[1..11], &entry[14..26], &entry[28..32]]
            .into_iter()
            .flat_map(|chunk| chunk.as_chunks::<2>().0)
            .map(|pair| u16::from_le_bytes(*pair));
        for (index, unit) in units.enumerate() {
            self.units[start + index] = unit;
        }
        self.next -= 1;
    }

    fn take(&mut self, entry: &[u8]) -> String {
        let slots = std::mem::take(&mut self.slots);
        let complete = std::mem::take(&mut self.next) == 0;
        let checksum = entry[..11]
            .iter()
            .fold(0u8, |sum, &byte| sum.rotate_right(1).wrapping_add(byte));
        if slots != 0 && complete && self.checksum == checksum {
            let units = &self.units[..slots * LFN_SLOT_UNITS];
            let end = units
                .iter()
                .position(|unit| matches!(unit, 0 | 0xffff))
                .unwrap_or(units.len());
            if end != 0 && end <= LFN_MAX_UNITS {
                return String::from_utf16_lossy(&units[..end])
                    .trim_end()
                    .to_owned();
            }
        }
        read_sfn_name(entry)
    }
}

pub(crate) fn read_sfn_name(entry: &[u8]) -> String {
    let name = String::from_utf8_lossy(&entry[0..8]).trim_end().to_string();
    let extension = String::from_utf8_lossy(&entry[8..11])
        .trim_end()
        .to_string();
    if extension.is_empty() {
        name
    } else {
        format!("{}.{}", name, extension)
    }
}
