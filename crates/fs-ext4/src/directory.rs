use crate::format::{
    require_extents_layout, EXT4_INLINE_DATA_FL, EXT4_XATTR_ENTRY_HEADER_SIZE,
    EXT4_XATTR_INDEX_SYSTEM, EXT4_XATTR_MAGIC, I_BLOCK_SIZE, S_IFDIR,
};
use crate::Ext4Reader;
use evidence_core::filesystem::{fs_out_of_memory, invalid_fs_data, CatalogMemory};
use std::io;

impl Ext4Reader {
    pub(crate) fn visit_directory_entries(
        &self,
        inode_number: u32,
        memory: &mut CatalogMemory<'_>,
        mut visit: impl FnMut(&str, u32, u8, &mut CatalogMemory<'_>) -> io::Result<bool>,
    ) -> io::Result<()> {
        let inode = self.read_inode(inode_number)?;
        if Self::inode_mode(&inode)? & S_IFDIR == 0 {
            return Err(invalid_fs_data(format!(
                "inode {} is not a directory",
                inode_number
            )));
        }
        if Self::inode_is_encrypted(&inode)? {
            return Err(evidence_core::filesystem::unsupported_fs(format!(
                "directory inode {} is encrypted",
                inode_number
            )));
        }
        require_extents_layout(&inode, &format!("directory inode {inode_number}"))?;
        let size = Self::inode_size(&inode)?;
        self.validate_declared_size(size)?;
        let length = usize::try_from(size)
            .map_err(|_| fs_out_of_memory("ext4 directory exceeds addressable memory"))?;
        // The destination and a read of a contiguous extent may coexist.
        let peak = length
            .checked_mul(2)
            .ok_or_else(|| fs_out_of_memory("ext4 directory scratch exceeds addressable memory"))?;
        let _scratch = memory.scratch(peak)?;
        let data = self.read_extent_range_with_memory(
            Self::inode_i_block(&inode),
            size,
            0,
            length,
            memory,
        )?;
        for (name, inode, file_type) in directory_records(&data) {
            if !visit(&String::from_utf8_lossy(name), inode, file_type, memory)? {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn resolve_path(&self, path: &str) -> io::Result<Option<(u32, bool)>> {
        self.resolve_path_with_memory(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn resolve_path_with_memory(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Option<(u32, bool)>> {
        let mut components = path.split('/').filter(|part| !part.is_empty()).peekable();
        let mut current_inode = 2;
        while let Some(component) = components.next() {
            let mut result = None;
            self.visit_directory_entries(current_inode, memory, |name, inode, file_type, _| {
                if name == component {
                    result = Some((inode, file_type == 2));
                }
                Ok(result.is_none())
            })?;
            match result {
                Some((inode, true)) if components.peek().is_some() => current_inode = inode,
                _ if components.peek().is_none() => return Ok(result),
                _ => return Ok(None),
            }
        }
        Ok(Some((current_inode, true)))
    }

    pub(crate) fn read_symlink_target(&self, inode: &[u8]) -> io::Result<String> {
        let size = Self::inode_size(inode)? as usize;
        if Self::inode_flags(inode)? & EXT4_INLINE_DATA_FL != 0 {
            let value = inline_data_value(Self::inode_i_block(inode))?;
            return Ok(decode_target(&value[..size.min(value.len())]));
        }
        if size < I_BLOCK_SIZE {
            let block = Self::inode_i_block(inode);
            let bytes = &block[..size.min(block.len())];
            Ok(decode_target(bytes))
        } else {
            let data = self.read_extent_data(Self::inode_i_block(inode), size as u64)?;
            Ok(String::from_utf8_lossy(&data).to_string())
        }
    }
}

fn directory_records(mut data: &[u8]) -> impl Iterator<Item = (&[u8], u32, u8)> {
    std::iter::from_fn(move || loop {
        let header = data.get(..8)?;
        let inode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let length = usize::from(u16::from_le_bytes([header[4], header[5]]));
        if length < 8 || !length.is_multiple_of(4) || length > data.len() {
            return None;
        }
        let (record, rest) = data.split_at(length);
        data = rest;
        if inode == 0 {
            continue;
        }
        if let Some(name) = record.get(8..8 + usize::from(header[6])) {
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            if !name.is_empty() {
                return Some((name, inode, header[7]));
            }
        }
    })
}

fn decode_target(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// Locates the "system.data" value holding an inline-data inode's payload
/// inside `i_block` (xattr ibody layout, see ext4 inline_data.rst). Values
/// spilled into an external xattr block are not reachable here and fail
/// closed as invalid.
fn inline_data_value(i_block: &[u8]) -> io::Result<&[u8]> {
    let magic = i_block
        .get(0..4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| invalid_fs_data("inline data header out of bounds"))?;
    if magic != EXT4_XATTR_MAGIC {
        return Err(invalid_fs_data(format!(
            "invalid inline data xattr magic 0x{magic:08X}"
        )));
    }
    let mut offset = 4usize;
    while offset + EXT4_XATTR_ENTRY_HEADER_SIZE <= i_block.len() {
        let entry = &i_block[offset..offset + EXT4_XATTR_ENTRY_HEADER_SIZE];
        let name_len = usize::from(entry[0]);
        let name_index = entry[1];
        let value_offset = usize::from(u16::from_le_bytes([entry[2], entry[3]]));
        let value_inum = u32::from_le_bytes(
            entry[4..8]
                .try_into()
                .map_err(|_| invalid_fs_data("disk parse error"))?,
        );
        let value_size = u32::from_le_bytes(
            entry[8..12]
                .try_into()
                .map_err(|_| invalid_fs_data("disk parse error"))?,
        ) as usize;
        if name_len == 0 && name_index == 0 {
            break;
        }
        let name_start = offset + EXT4_XATTR_ENTRY_HEADER_SIZE;
        let name_end = name_start + name_len;
        if name_end > i_block.len() {
            return Err(invalid_fs_data("inline data xattr name exceeds i_block"));
        }
        if name_index == EXT4_XATTR_INDEX_SYSTEM && i_block[name_start..name_end] == *b"data" {
            if value_inum != 0 {
                return Err(evidence_core::filesystem::unsupported_fs(
                    "inline data value is stored in another inode",
                ));
            }
            let value_end = value_offset
                .checked_add(value_size)
                .ok_or_else(|| invalid_fs_data("inline data value range overflows"))?;
            if value_end > i_block.len() {
                return Err(invalid_fs_data("inline data value exceeds i_block"));
            }
            return Ok(&i_block[value_offset..value_end]);
        }
        offset = name_end
            .checked_add(3)
            .map(|end| end & !3)
            .ok_or_else(|| invalid_fs_data("inline data xattr entry overflows"))?;
    }
    Err(invalid_fs_data(
        "inline data inode has no system.data value",
    ))
}
