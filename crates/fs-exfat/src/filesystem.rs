use crate::reader::ExfatReader;
use crate::types::{ATTR_ARCHIVE, ATTR_HIDDEN, ATTR_READ_ONLY, ATTR_SYSTEM};
use evidence_core::filesystem::{
    fs_node_with_attributes, is_special_directory_name, node_with_parent_path_with_separator,
    path_is_not_directory, path_not_found, push_catalog_node, root_node, CatalogMemory,
    FileSystemReader, FsNode,
};
use std::io::{self, Read};

impl FileSystemReader for ExfatReader {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        evidence_core::FileSystemReadCapabilities {
            range: evidence_core::FileRangeMode::BoundedRandom,
            seek: evidence_core::FileSeekMode::WholeFileBuffer,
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
        let entry = self
            .resolve_path_with_memory(path, memory)?
            .ok_or_else(|| path_not_found(path))?;
        if !entry.is_dir {
            return Err(path_is_not_directory(path));
        }

        let mut nodes = Vec::new();
        self.visit_directory_entries(
            entry.cluster,
            entry.no_fat_chain,
            entry.data_length,
            memory,
            |entry, memory| {
                if is_special_directory_name(&entry.name) {
                    return Ok(());
                }
                let is_dir = entry.is_directory();
                let mut node = fs_node_with_attributes(
                    entry.name,
                    is_dir,
                    entry.data_length,
                    entry.attributes & ATTR_HIDDEN != 0,
                    entry.attributes & ATTR_SYSTEM != 0,
                    false,
                    entry.created_at,
                    entry.modified_at,
                    entry.accessed_at,
                );
                node.read_only = entry.attributes & ATTR_READ_ONLY != 0;
                node.archive = entry.attributes & ATTR_ARCHIVE != 0;
                push_catalog_node(
                    &mut nodes,
                    node_with_parent_path_with_separator(node, path, '\\'),
                    &mut |bytes| memory.retain(bytes),
                )
            },
        )?;
        Ok(nodes)
    }

    fn open_file(&self, path: &str) -> io::Result<Box<dyn Read>> {
        Ok(Box::new(self.open_file_cursor(path)?))
    }

    fn open_file_seekable(&self, path: &str) -> io::Result<Box<dyn evidence_core::ReadSeek>> {
        Ok(Box::new(self.open_file_cursor(path)?))
    }

    fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        ExfatReader::read_file_range(self, path, offset, length)
    }

    fn data_source_name(&self) -> &str {
        "exFAT"
    }
}
