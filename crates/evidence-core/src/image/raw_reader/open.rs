use super::formats::{
    open_dynamic_vhd, open_qcow2, open_vhdx, read_qcow_backing_path, read_vhd_footer,
    read_vhd_parent_name, read_vhdx_parent_path, resolve_vhd_parent_path,
};
use super::*;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

mod vmdk;
use vmdk::{read_vmdk_descriptor, VMDK_SECTOR_SIZE};

const MAX_CHAIN_DEPTH: usize = 16;
impl RawImageReader {
    /// Opens a raw image or a supported monolithic-flat VMDK descriptor.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with_backing_scope(path, &mut |_| Ok(()))
    }

    pub fn open_with_backing_scope(
        path: &Path,
        bind: &mut dyn FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        Self::open_with_admission(path, bind, &mut |_, _| Ok(None))
    }

    /// Reserve temporary buffers and retained metadata before allocating.
    /// For retained tables the callback owns the reservation through the
    /// lifetime of the reader or the open plan made from it.
    pub fn open_with_admission<'a>(
        path: &Path,
        bind: &'a mut dyn FnMut(&Path) -> io::Result<()>,
        reserve: &'a mut Reserve<'a>,
    ) -> io::Result<Self> {
        Self::open_with_depth(path, 0, &mut OpenAdmission { bind, reserve })
    }

    fn open_with_depth(
        path: &Path,
        depth: usize,
        admission: &mut OpenAdmission<'_>,
    ) -> io::Result<Self> {
        if depth > MAX_CHAIN_DEPTH {
            return Err(invalid_data("virtual disk parent chain is too deep"));
        }
        (admission.bind)(path)?;
        reject_split_raw_member(path)?;
        if let Some(vhd) = read_vhd_footer(path)? {
            return open_vhd_source(path, vhd, depth, admission);
        }
        if let Some(reader) = open_virtual_source(path, depth, admission)? {
            return Ok(reader);
        }
        open_raw_or_vmdk(path, admission)
    }

    pub fn path(&self) -> &Path {
        &self.info.path
    }

    pub fn len(&self) -> u64 {
        self.info.size
    }

    pub fn is_empty(&self) -> bool {
        self.info.size == 0
    }

    pub fn backing_paths(&self) -> &[PathBuf] {
        &self.backing_paths
    }
}

fn open_vhd_source(
    path: &Path,
    vhd: super::formats::VhdFooter,
    depth: usize,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<RawImageReader> {
    let file = File::open(path)?;
    let physical_len = file.metadata()?.len();
    if vhd.disk_type == 3 {
        return Ok(RawImageReader {
            backend: open_dynamic_vhd(file, path, &vhd, None, admission)?,
            info: ReaderInfo {
                path: path.to_path_buf(),
                size: vhd.virtual_size,
                kind: "vhd-dynamic".into(),
            },
            cursor: 0,
            metrics: Default::default(),
            backing_paths: vec![path.to_path_buf()],
        });
    }
    if vhd.disk_type == 4 {
        let parent_name = read_vhd_parent_name(path)?;
        let parent_path = resolve_vhd_parent_path(path, &parent_name)?;
        let parent_reader = RawImageReader::open_with_depth(&parent_path, depth + 1, admission)?;
        if parent_reader.len() < vhd.virtual_size {
            return Err(invalid_data("VHD parent is smaller than child"));
        }
        let parent_paths = parent_reader.backing_paths.clone();
        return Ok(RawImageReader {
            backend: open_dynamic_vhd(
                file,
                path,
                &vhd,
                Some(Box::new(parent_reader.backend)),
                admission,
            )?,
            info: ReaderInfo {
                path: path.to_path_buf(),
                size: vhd.virtual_size,
                kind: "vhd-differencing".into(),
            },
            cursor: 0,
            metrics: Default::default(),
            backing_paths: std::iter::once(path.to_path_buf())
                .chain(parent_paths)
                .collect(),
        });
    }
    if vhd.disk_type != 2 {
        return Err(invalid_data("VHD footer has an unsupported disk type"));
    }
    let data_len = physical_len
        .checked_sub(512)
        .ok_or_else(|| invalid_data("fixed VHD is missing its footer"))?;
    if vhd.virtual_size == 0 || data_len < vhd.virtual_size {
        return Err(invalid_data("fixed VHD is truncated"));
    }
    Ok(RawImageReader {
        backend: Backend::Flat {
            file,
            path: path.to_path_buf(),
            base_offset: 0,
        },
        info: ReaderInfo {
            path: path.to_path_buf(),
            size: vhd.virtual_size,
            kind: "vhd-fixed".to_string(),
        },
        cursor: 0,
        metrics: Default::default(),
        backing_paths: vec![path.to_path_buf()],
    })
}

fn open_virtual_source(
    path: &Path,
    depth: usize,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<RawImageReader>> {
    let (qcow_parent, qcow_parent_paths) = match read_qcow_backing_path(path, admission)? {
        Some(parent_path) => {
            let parent_reader =
                RawImageReader::open_with_depth(&parent_path, depth + 1, admission)?;
            let parent_paths = parent_reader.backing_paths.clone();
            (Some(Box::new(parent_reader.backend)), parent_paths)
        }
        None => (None, Vec::new()),
    };
    if let Some((backend, virtual_size)) = open_qcow2(path, qcow_parent, admission)? {
        return Ok(Some(RawImageReader {
            backend,
            info: ReaderInfo {
                path: path.to_path_buf(),
                size: virtual_size,
                kind: "qcow2".into(),
            },
            cursor: 0,
            metrics: Default::default(),
            backing_paths: std::iter::once(path.to_path_buf())
                .chain(qcow_parent_paths)
                .collect(),
        }));
    }
    let (vhdx_parent, vhdx_parent_paths) = match read_vhdx_parent_path(path, admission)? {
        Some(parent_path) => {
            let parent_reader =
                RawImageReader::open_with_depth(&parent_path, depth + 1, admission)?;
            let parent_paths = parent_reader.backing_paths.clone();
            (Some(Box::new(parent_reader.backend)), parent_paths)
        }
        None => (None, Vec::new()),
    };
    if let Some((backend, virtual_size)) = open_vhdx(path, vhdx_parent, admission)? {
        return Ok(Some(RawImageReader {
            backend,
            info: ReaderInfo {
                path: path.to_path_buf(),
                size: virtual_size,
                kind: "vhdx".into(),
            },
            cursor: 0,
            metrics: Default::default(),
            backing_paths: std::iter::once(path.to_path_buf())
                .chain(vhdx_parent_paths)
                .collect(),
        }));
    }
    Ok(None)
}

fn open_raw_or_vmdk(path: &Path, admission: &mut OpenAdmission<'_>) -> io::Result<RawImageReader> {
    let descriptor = read_vmdk_descriptor(path, admission)?;
    let (backend, logical_len, kind, backing_paths) = match descriptor {
        Some((extent, sector_count)) => {
            (admission.bind)(&extent)?;
            let file = File::open(&extent)?;
            let extent_len = file.metadata()?.len();
            let logical_len = sector_count
                .checked_mul(VMDK_SECTOR_SIZE)
                .ok_or_else(|| invalid_data("VMDK logical size overflows u64"))?;
            if logical_len == 0 {
                return Err(invalid_data("VMDK extent has zero logical sectors"));
            }
            if extent_len < logical_len {
                return Err(invalid_data(format!(
                    "VMDK FLAT extent is truncated: expected at least {logical_len} bytes, found {extent_len}"
                )));
            }
            (
                Backend::Flat {
                    file,
                    path: extent.clone(),
                    base_offset: 0,
                },
                logical_len,
                "vmdk",
                vec![path.to_path_buf(), extent],
            )
        }
        None => {
            let file = File::open(path)?;
            let metadata = file.metadata()?;
            if metadata.is_dir() {
                return Err(invalid_data(format!(
                    "cannot open directory as raw image: {}",
                    path.display()
                )));
            }
            (
                Backend::Flat {
                    file,
                    path: path.to_path_buf(),
                    base_offset: 0,
                },
                metadata.len(),
                "raw",
                vec![path.to_path_buf()],
            )
        }
    };
    Ok(RawImageReader {
        backend,
        info: ReaderInfo {
            path: path.to_path_buf(),
            size: logical_len,
            kind: kind.to_string(),
        },
        cursor: 0,
        metrics: Default::default(),
        backing_paths,
    })
}
fn reject_split_raw_member(path: &Path) -> io::Result<()> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if extension.len() != 3 || !extension.bytes().all(|byte| byte.is_ascii_digit()) {
        return Ok(());
    }
    let index = extension.parse::<u16>().unwrap_or(0);
    let belongs_to_split_set = (index == 1 && path.with_extension("002").is_file())
        || (index > 1 && path.with_extension("001").is_file());
    if belongs_to_split_set {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "split RAW image sets are unsupported; provide a single-file image",
        ));
    }
    Ok(())
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
