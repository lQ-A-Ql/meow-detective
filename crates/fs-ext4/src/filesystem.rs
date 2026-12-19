use crate::format::{require_extents_layout, S_IFDIR, S_IFLNK};
use crate::Ext4Reader;
use evidence_core::filesystem::{
    file_not_found, fs_node_without_timestamps, invalid_fs_data, is_special_directory_name,
    node_with_parent_path, path_is_directory, path_not_found, push_catalog_node, root_node,
    CatalogMemory, FileSystemReader, FsNode,
};
use std::io::{self, Read};

impl FileSystemReader for Ext4Reader {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        evidence_core::FileSystemReadCapabilities {
            range: evidence_core::FileRangeMode::BoundedRandom,
            seek: evidence_core::FileSeekMode::Unavailable,
        }
    }

    fn root(&self) -> io::Result<FsNode> {
        Ok(root_node())
    }

    fn list_children(&self, path: &str) -> io::Result<Vec<FsNode>> {
        self.list_catalog_children(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    fn list_catalog_children(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Vec<FsNode>> {
        let (inode_number, is_dir) = self
            .resolve_path_with_memory(path, memory)?
            .ok_or_else(|| path_not_found(path))?;
        if !is_dir {
            return Err(evidence_core::filesystem::path_is_not_directory(path));
        }
        let mut nodes = Vec::new();
        self.visit_directory_entries(
            inode_number,
            memory,
            |name, child_inode, file_type, memory| {
                if is_special_directory_name(name) {
                    return Ok(true);
                }
                let fallback_is_dir = file_type == 2;
                let inode = self.read_inode(child_inode)?;
                let mode = Self::inode_mode(&inode)?;
                let is_dir = mode & 0xF000 == S_IFDIR;
                if is_dir != fallback_is_dir && file_type != 0 {
                    return Err(invalid_fs_data(format!(
                        "directory entry `{name}` inode type disagrees with directory file type"
                    )));
                }
                let size = if is_dir { 0 } else { Self::inode_size(&inode)? };
                let mut node = fs_node_without_timestamps(name.to_owned(), is_dir, size);
                node.read_only = mode & 0o222 == 0;
                node.encrypted = Self::inode_is_encrypted(&inode)?;
                node.unix_mode = Some(u32::from(mode));
                node.created_at = Self::inode_created_at(&inode);
                node.modified_at = Self::inode_modified_at(&inode);
                node.accessed_at = Self::inode_accessed_at(&inode);
                node.changed_at = Self::inode_changed_at(&inode);
                push_catalog_node(
                    &mut nodes,
                    node_with_parent_path(node, path),
                    &mut |bytes| memory.retain(bytes),
                )?;
                Ok(true)
            },
        )?;
        Ok(nodes)
    }

    fn open_file(&self, path: &str) -> io::Result<Box<dyn Read>> {
        let inode = self.resolve_file_inode(path)?;
        if Self::inode_is_encrypted(&inode)? {
            return Err(evidence_core::filesystem::unsupported_fs(format!(
                "file `{path}` is encrypted"
            )));
        }
        if Self::inode_mode(&inode)? & 0xF000 == S_IFLNK {
            return Ok(Box::new(io::Cursor::new(
                self.read_symlink_target(&inode)?.into_bytes(),
            )));
        }
        require_extents_layout(&inode, path)?;
        let data = self.read_extent_data(Self::inode_i_block(&inode), Self::inode_size(&inode)?)?;
        Ok(Box::new(io::Cursor::new(data)))
    }

    fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let inode = self.resolve_file_inode(path)?;
        if Self::inode_is_encrypted(&inode)? {
            return Err(evidence_core::filesystem::unsupported_fs(format!(
                "file `{path}` is encrypted"
            )));
        }
        if Self::inode_mode(&inode)? & 0xF000 == S_IFLNK {
            let target = self.read_symlink_target(&inode)?.into_bytes();
            let start = usize::try_from(offset)
                .ok()
                .map(|start| start.min(target.len()))
                .unwrap_or(target.len());
            let end = start.saturating_add(length).min(target.len());
            return Ok(target[start..end].to_vec());
        }
        require_extents_layout(&inode, path)?;
        self.read_extent_data_range(
            Self::inode_i_block(&inode),
            Self::inode_size(&inode)?,
            offset,
            length,
        )
    }

    fn data_source_name(&self) -> &str {
        "ext4"
    }
}

impl Ext4Reader {
    fn resolve_file_inode(&self, path: &str) -> io::Result<Vec<u8>> {
        let (inode_number, is_dir) = self
            .resolve_path(path)?
            .ok_or_else(|| file_not_found(path))?;
        if is_dir {
            return Err(path_is_directory(path));
        }
        self.read_inode(inode_number)
    }
}
