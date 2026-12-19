use std::io::{self, Read, Seek, SeekFrom};

use evidence_core::filesystem::{
    fs_node_without_timestamps, node_with_parent_path, path_is_directory, path_is_not_directory,
    push_catalog_node, root_node, CatalogMemory, FileSystemReader, FsNode,
};

use crate::{F2fsError, F2fsReader};

impl FileSystemReader for F2fsReader {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        evidence_core::FileSystemReadCapabilities {
            range: evidence_core::FileRangeMode::BoundedRandom,
            seek: evidence_core::FileSeekMode::Native,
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
        let inode = self
            .resolve_path_with_memory(path, memory)
            .map_err(F2fsError::into_io)?;
        if !inode.is_directory() {
            return Err(path_is_not_directory(path));
        }
        let mut nodes = Vec::new();
        self.visit_directory(&inode, memory, |entry, memory| {
            let inode = self.read_inode(entry.inode)?;
            let is_directory = inode.is_directory();
            if entry.file_type == 2 && !is_directory {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "directory entry `{}` has inconsistent file type",
                        entry.name
                    ),
                )
                .into());
            }
            let mut node = fs_node_without_timestamps(
                entry.name,
                is_directory,
                if is_directory { 0 } else { inode.size },
            );
            node.read_only = inode.mode & 0o222 == 0;
            node.unix_mode = Some(u32::from(inode.mode));
            node.encrypted = inode.is_encrypted();
            push_catalog_node(
                &mut nodes,
                node_with_parent_path(node, path),
                &mut |bytes| memory.retain(bytes),
            )?;
            Ok(())
        })
        .map_err(F2fsError::into_io)?;
        Ok(nodes)
    }

    fn open_file(&self, path: &str) -> io::Result<Box<dyn Read>> {
        let inode = self.resolve_path(path).map_err(F2fsError::into_io)?;
        if inode.is_directory() {
            return Err(path_is_directory(path));
        }
        Ok(Box::new(
            self.open_file_data(&inode).map_err(F2fsError::into_io)?,
        ))
    }

    fn open_file_seekable(&self, path: &str) -> io::Result<Box<dyn evidence_core::ReadSeek>> {
        let inode = self.resolve_path(path).map_err(F2fsError::into_io)?;
        if inode.is_directory() {
            return Err(path_is_directory(path));
        }
        Ok(Box::new(
            self.open_file_data(&inode).map_err(F2fsError::into_io)?,
        ))
    }

    fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let inode = self.resolve_path(path).map_err(F2fsError::into_io)?;
        if inode.is_directory() {
            return Err(path_is_directory(path));
        }
        if offset >= inode.size || length == 0 {
            return Ok(Vec::new());
        }
        let mut file = self.open_file_data(&inode).map_err(F2fsError::into_io)?;
        file.seek(SeekFrom::Start(offset))?;
        let bounded = length.min(usize::try_from(inode.size - offset).unwrap_or(usize::MAX));
        let mut bytes = vec![0u8; bounded];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn data_source_name(&self) -> &str {
        "F2FS"
    }
}
