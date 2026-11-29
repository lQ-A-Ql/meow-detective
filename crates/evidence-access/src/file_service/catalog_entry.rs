use domain::{DataSourceId, EntryType, FileEntry, FileEntryId};
use evidence_core::FsNode;

pub fn extension(name: &str) -> Option<String> {
    if name.starts_with('.') {
        return None;
    }
    name.rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| !extension.is_empty())
        .map(str::to_owned)
}

pub fn visibility(name: &str, path: &str, hidden: bool, system: bool) -> (bool, bool) {
    let inferred_system = super::visibility::inferred_system_name(name)
        || super::visibility::inferred_system_path(path);
    (
        hidden || super::visibility::inferred_hidden_name(name) || inferred_system,
        system || inferred_system,
    )
}

pub fn child(
    source: &DataSourceId,
    parent: &FileEntryId,
    id: &FileEntryId,
    node: &FsNode,
) -> FileEntry {
    let (hidden, system) = visibility(&node.name, &node.path, node.hidden, node.system);
    FileEntry {
        id: id.clone(),
        parent_id: Some(parent.clone()),
        data_source_id: source.clone(),
        path: node.path.clone(),
        name: node.name.clone(),
        entry_type: if node.is_dir {
            EntryType::Directory
        } else {
            EntryType::File
        },
        size: (!node.is_dir).then_some(node.size),
        ext: (!node.is_dir).then(|| extension(&node.name)).flatten(),
        deleted: false,
        hidden,
        system,
        encrypted: node.encrypted,
        read_only: node.read_only,
        archive: node.archive,
        unix_mode: node.unix_mode,
        created_at: node.created_at,
        modified_at: node.modified_at,
        accessed_at: node.accessed_at,
        changed_at: node.changed_at,
        hash_sha256: None,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/catalog_entry.rs"]
mod tests;
