use crate::filesystem::{FileSystemReader, FsNode};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::UNIX_EPOCH;

use super::read_control::ReadControl;

pub struct LogicalFsReader {
    root: PathBuf,
    data_source_name: String,
    control: ReadControl,
}

impl LogicalFsReader {
    pub fn open(path: &Path, data_source_name: &str) -> io::Result<Self> {
        Self::open_controlled(path, data_source_name, ReadControl::default())
    }

    pub fn open_with_control(
        path: &Path,
        data_source_name: &str,
        cancel: Arc<AtomicBool>,
        deadline_unix_ms: Option<u64>,
    ) -> io::Result<Self> {
        Self::open_controlled(
            path,
            data_source_name,
            ReadControl::new(cancel, deadline_unix_ms),
        )
    }

    fn open_controlled(
        path: &Path,
        data_source_name: &str,
        control: ReadControl,
    ) -> io::Result<Self> {
        control.check()?;
        let canonical = path.canonicalize()?;
        control.check()?;
        Ok(Self {
            root: canonical,
            data_source_name: data_source_name.to_string(),
            control,
        })
    }

    fn to_relative(&self, full: &Path) -> String {
        full.strip_prefix(&self.root)
            .map(path_to_relative_string)
            .unwrap_or_else(|_| full.display().to_string())
    }

    fn to_full(&self, relative: &str) -> io::Result<PathBuf> {
        self.control.check()?;
        if relative.is_empty() {
            return Ok(self.root.clone());
        }
        if relative.as_bytes().contains(&0) || relative.contains('\\') {
            return Err(invalid_path("logical path contains an invalid separator"));
        }
        let relative_path = Path::new(relative);
        if relative_path.is_absolute()
            || relative_path.components().any(|component| {
                matches!(
                    component,
                    Component::Prefix(_) | Component::RootDir | Component::ParentDir
                )
            })
        {
            return Err(invalid_path("logical path escapes the data source root"));
        }

        let full = self.root.join(relative_path);
        let mut check = self.root.clone();
        for component in relative_path.components() {
            self.control.check()?;
            let Component::Normal(name) = component else {
                continue;
            };
            check.push(name);
            let metadata = fs::symlink_metadata(&check)?;
            if metadata.file_type().is_symlink() {
                return Err(invalid_path(
                    "symlinks are not readable through a logical source",
                ));
            }
        }
        let canonical = full.canonicalize()?;
        self.control.check()?;
        if !canonical.starts_with(&self.root) {
            return Err(invalid_path("logical path escapes the data source root"));
        }
        Ok(canonical)
    }

    fn node_from_entry(&self, entry: &fs::DirEntry) -> io::Result<FsNode> {
        let full = entry.path();
        let metadata = fs::symlink_metadata(&full)?;
        let root = FsNode {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: self.to_relative(&full),
            is_dir: metadata.is_dir() && !metadata.file_type().is_symlink(),
            size: metadata.len(),
            hidden: is_hidden_path(&full),
            system: is_system_path(&full),
            read_only: metadata.permissions().readonly(),
            encrypted: false,
            // Host filesystem metadata exposes no archive bit.
            archive: false,
            unix_mode: None,
            created_at: system_time_to_utc(metadata.created().ok()),
            modified_at: system_time_to_utc(metadata.modified().ok()),
            accessed_at: system_time_to_utc(metadata.accessed().ok()),
            changed_at: None,
        };
        self.control.check()?;
        Ok(root)
    }
}

impl FileSystemReader for LogicalFsReader {
    fn read_capabilities(&self) -> super::FileSystemReadCapabilities {
        super::FileSystemReadCapabilities {
            range: super::FileRangeMode::Unavailable,
            seek: super::FileSeekMode::Unavailable,
        }
    }

    fn root(&self) -> io::Result<FsNode> {
        self.control.check()?;
        let metadata = self.root.metadata()?;
        Ok(FsNode {
            name: self
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.data_source_name.clone()),
            path: String::new(),
            is_dir: true,
            size: 0,
            hidden: is_hidden_path(&self.root),
            system: is_system_path(&self.root),
            read_only: metadata.permissions().readonly(),
            encrypted: false,
            // Host filesystem metadata exposes no archive bit.
            archive: false,
            unix_mode: None,
            created_at: system_time_to_utc(metadata.created().ok()),
            modified_at: system_time_to_utc(metadata.modified().ok()),
            accessed_at: system_time_to_utc(metadata.accessed().ok()),
            changed_at: None,
        })
    }

    fn list_children(&self, relative_path: &str) -> io::Result<Vec<FsNode>> {
        self.list_catalog_children(
            relative_path,
            &mut super::CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    fn list_catalog_children(
        &self,
        relative_path: &str,
        memory: &mut super::CatalogMemory<'_>,
    ) -> io::Result<Vec<FsNode>> {
        let full = self.to_full(relative_path)?;
        let dir = fs::read_dir(&full)?;
        let mut children = Vec::new();
        for entry in dir {
            self.control.check()?;
            super::push_catalog_node(
                &mut children,
                self.node_from_entry(&entry?)?,
                &mut |bytes| memory.retain(bytes),
            )?;
        }
        children.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.control.check()?;
        Ok(children)
    }

    fn open_file(&self, relative_path: &str) -> io::Result<Box<dyn Read>> {
        let full = self.to_full(relative_path)?;
        let file = fs::File::open(full)?;
        self.control.check()?;
        Ok(Box::new(file))
    }

    fn data_source_name(&self) -> &str {
        &self.data_source_name
    }
}

#[cfg(windows)]
fn is_hidden_path(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
        || fs::symlink_metadata(path)
            .map(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
            .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_hidden_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

#[cfg(windows)]
fn is_system_path(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_SYSTEM != 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_system_path(_path: &Path) -> bool {
    false
}

fn system_time_to_utc(st: Option<std::time::SystemTime>) -> Option<chrono::DateTime<chrono::Utc>> {
    st.and_then(|t| {
        t.duration_since(UNIX_EPOCH).ok().map(|d| {
            chrono::DateTime::from_timestamp(d.as_secs() as i64, d.subsec_nanos())
                .unwrap_or_default()
        })
    })
}

fn path_to_relative_string(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .filter(|component| !component.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn invalid_path(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

#[cfg(test)]
#[path = "../../tests/unit/filesystem/logical_fs.rs"]
mod tests;
