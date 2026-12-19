use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use evidence_core::filesystem::path_components;
use evidence_core::filesystem::CatalogMemory;
use evidence_core::EvidenceReader;

use crate::checkpoint::Checkpoint;
use crate::directory::{parse_directory_block, parse_inline_directory, DirectoryEntry};
use crate::file::{validate_data_block, F2fsFile};
use crate::inode::F2fsInode;
use crate::io::{block_offset, read_exact_at, SharedReader};
use crate::nat::NatTable;
use crate::node::{new_node_cache, F2fsBlockResolver, F2fsNodeContext, NodeCache};
use crate::{F2fsError, F2fsSuperblock, Result, F2FS_BLOCK_SIZE};

pub struct F2fsReader {
    pub(crate) source: SharedReader,
    pub(crate) volume_offset: u64,
    pub(crate) superblock: F2fsSuperblock,
    nat: Arc<NatTable>,
    node_cache: NodeCache,
    inode_cache: Mutex<HashMap<u32, Arc<F2fsInode>>>,
}

impl F2fsReader {
    pub fn open(source: Box<dyn EvidenceReader>, volume_offset: u64) -> Result<Self> {
        let source = Arc::new(Mutex::new(source));
        let superblock = F2fsSuperblock::read(&source, volume_offset)?;
        validate_source_size(&source, volume_offset, &superblock)?;
        let checkpoint = Checkpoint::read(&source, volume_offset, &superblock)?;
        let _checkpoint_version = checkpoint.version;
        let nat = Arc::new(NatTable::new(&superblock, &checkpoint));
        let reader = Self {
            source,
            volume_offset,
            superblock,
            nat,
            node_cache: new_node_cache(),
            inode_cache: Mutex::new(HashMap::new()),
        };
        let root = reader.read_inode(reader.superblock.root_inode)?;
        if !root.is_directory() {
            return Err(F2fsError::Invalid(
                "F2FS root inode is not a directory".to_string(),
            ));
        }
        Ok(reader)
    }

    pub fn superblock(&self) -> &F2fsSuperblock {
        &self.superblock
    }

    pub(crate) fn read_inode(&self, nid: u32) -> Result<Arc<F2fsInode>> {
        if let Some(inode) = self
            .inode_cache
            .lock()
            .map_err(|_| F2fsError::Invalid("inode cache lock is poisoned".to_string()))?
            .get(&nid)
            .cloned()
        {
            return Ok(inode);
        }
        let nat = self.nat.lookup(&self.source, self.volume_offset, nid)?;
        if nat.inode != nid {
            return Err(F2fsError::Invalid(format!(
                "NAT entry {nid} belongs to inode {}",
                nat.inode
            )));
        }
        if nat.block < self.superblock.main_block
            || u64::from(nat.block) >= self.superblock.block_count
        {
            return Err(F2fsError::Invalid(format!(
                "inode {nid} node block {} is outside the main area",
                nat.block
            )));
        }
        let bytes = read_exact_at(
            &self.source,
            block_offset(self.volume_offset, nat.block)?,
            F2FS_BLOCK_SIZE,
        )?;
        let inode = Arc::new(F2fsInode::parse(&bytes, nid, nat.inode)?);
        let mut cache = self
            .inode_cache
            .lock()
            .map_err(|_| F2fsError::Invalid("inode cache lock is poisoned".to_string()))?;
        // Keep cache memory bounded by the reader, not by file count.
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(nid, Arc::clone(&inode));
        Ok(inode)
    }

    pub(crate) fn resolve_path(&self, path: &str) -> Result<Arc<F2fsInode>> {
        self.resolve_path_with_memory(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn resolve_path_with_memory(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> Result<Arc<F2fsInode>> {
        let mut inode = self.read_inode(self.superblock.root_inode)?;
        for component in path_components(path) {
            let mut child = None;
            self.visit_directory(&inode, memory, |entry, _| {
                if child.is_none() && entry.name == component {
                    child = Some(entry.inode);
                }
                Ok(())
            })?;
            inode = self.read_inode(child.ok_or_else(|| F2fsError::NotFound(path.to_string()))?)?;
        }
        Ok(inode)
    }

    pub(crate) fn visit_directory(
        &self,
        inode: &F2fsInode,
        memory: &mut CatalogMemory<'_>,
        mut visit: impl FnMut(DirectoryEntry, &mut CatalogMemory<'_>) -> Result<()>,
    ) -> Result<()> {
        if !inode.is_directory() {
            return Err(F2fsError::Invalid(format!(
                "inode {} is not a directory",
                inode.nid
            )));
        }
        inode.require_readable_data("directory entries")?;
        // One raw block plus its bounded entry vector and borrowed names copied
        // out of the slot table. No directory-sized intermediate is needed.
        let _scratch = memory.scratch(F2FS_BLOCK_SIZE * 5)?;
        if let Some(data) = inode.inline_directory_data() {
            for entry in parse_inline_directory(data)? {
                visit(entry, memory)?;
            }
            return Ok(());
        }
        inode.require_external_data("directory entries")?;
        let block_count = inode.required_blocks()?;
        let resolver = self.block_resolver(inode, block_count)?;
        for logical_block in 0..block_count {
            let block = resolver.resolve(logical_block)?;
            if block == 0 {
                continue;
            }
            validate_data_block(
                block,
                self.superblock.main_block,
                self.superblock.block_count,
            )?;
            let bytes = read_exact_at(
                &self.source,
                block_offset(self.volume_offset, block)?,
                F2FS_BLOCK_SIZE,
            )?;
            for entry in parse_directory_block(&bytes)? {
                visit(entry, memory)?;
            }
        }
        Ok(())
    }

    pub(crate) fn open_file_data(&self, inode: &F2fsInode) -> Result<F2fsFile> {
        if !inode.is_regular() && !inode.is_symlink() {
            return Err(F2fsError::Invalid(format!(
                "inode {} has no readable file data",
                inode.nid
            )));
        }
        inode.require_readable_data("file data")?;
        if let Some(data) = inode.inline_file_data() {
            return F2fsFile::from_inline(inode.size, data);
        }
        inode.require_external_data("file data")?;
        let required_blocks = inode.required_blocks()?;
        let resolver = self.block_resolver(inode, required_blocks)?;
        Ok(F2fsFile::new(
            Arc::clone(&self.source),
            self.volume_offset,
            self.superblock.main_block,
            self.superblock.block_count,
            inode.size,
            resolver,
        ))
    }

    fn block_resolver(
        &self,
        inode: &F2fsInode,
        required_blocks: usize,
    ) -> Result<F2fsBlockResolver> {
        let context = F2fsNodeContext::new(
            Arc::clone(&self.source),
            Arc::clone(&self.nat),
            Arc::clone(&self.node_cache),
            self.volume_offset,
            &self.superblock,
        );
        F2fsBlockResolver::new(
            context,
            inode.nid,
            inode.data_blocks.clone(),
            inode.node_ids,
            required_blocks,
        )
    }
}

fn validate_source_size(
    source: &SharedReader,
    volume_offset: u64,
    superblock: &F2fsSuperblock,
) -> Result<()> {
    let expected_end = superblock
        .block_count
        .checked_mul(F2FS_BLOCK_SIZE as u64)
        .and_then(|size| volume_offset.checked_add(size))
        .ok_or_else(|| F2fsError::Invalid("filesystem size overflows".to_string()))?;
    let actual_size = source
        .lock()
        .map_err(|_| F2fsError::Invalid("evidence reader lock is poisoned".to_string()))?
        .info()
        .size;
    if expected_end > actual_size {
        return Err(F2fsError::Invalid(format!(
            "F2FS declares end offset {expected_end}, beyond source size {actual_size}"
        )));
    }
    Ok(())
}
