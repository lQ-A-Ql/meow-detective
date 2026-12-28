use super::parent::{decode_vhdx_parent_name, resolve_image_parent_path};
use super::{invalid_data, read_backend, Backend};
use crate::image::raw_reader::{OpenAdmission, RawImageReader, ReaderInfo};
use byteorder::{ByteOrder, LittleEndian};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAX_VHDX_BAT_BYTES: u64 = 16 * 1024 * 1024;

pub(super) fn read(
    file: &mut File,
    block_size: u64,
    chunk_ratio: u64,
    bat: &[u64],
    parent: &mut Option<Box<Backend>>,
    offset: u64,
    buf: &mut [u8],
) -> io::Result<usize> {
    let mut done = 0usize;
    while done < buf.len() {
        let logical = offset
            .checked_add(done as u64)
            .ok_or_else(|| invalid_data("VHDX read offset overflows u64"))?;
        let index = usize::try_from(logical / block_size)
            .map_err(|_| invalid_data("VHDX block index overflow"))?;
        let within = logical % block_size;
        let amount = (buf.len() - done).min((block_size - within) as usize);
        let bat_index = index
            .checked_add(index / chunk_ratio as usize)
            .ok_or_else(|| invalid_data("VHDX BAT index overflows usize"))?;
        let descriptor = bat.get(bat_index).copied().unwrap_or(0);
        let state = descriptor & 0x7;
        if state == 6 {
            let physical = (descriptor & 0xffff_ffff_fff0_0000)
                .checked_add(within)
                .ok_or_else(|| invalid_data("VHDX block offset overflows u64"))?;
            file.seek(SeekFrom::Start(physical))?;
            file.read_exact(&mut buf[done..done + amount])?;
        } else if matches!(state, 0 | 1) {
            if let Some(parent) = parent.as_mut() {
                read_backend(parent, logical, &mut buf[done..done + amount])?;
            } else {
                buf[done..done + amount].fill(0);
            }
        } else if state == 7 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "VHDX partially present blocks require sector bitmap support",
            ));
        } else {
            buf[done..done + amount].fill(0);
        }
        done += amount;
    }
    Ok(done)
}

struct Metadata {
    block_size: u64,
    virtual_size: u64,
    parent: Option<PathBuf>,
}

fn vhdx_guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&data1.to_le_bytes());
    out[4..6].copy_from_slice(&data2.to_le_bytes());
    out[6..8].copy_from_slice(&data3.to_le_bytes());
    out[8..].copy_from_slice(&data4);
    out
}

pub(in crate::image::raw_reader) fn open_vhdx(
    path: &Path,
    depth: usize,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<RawImageReader>> {
    let mut file = File::open(path)?;
    let mut signature = [0u8; 8];
    if file.read_exact(&mut signature).is_err() || &signature != b"vhdxfile" {
        return Ok(None);
    }
    let (bat_offset, bat_length, metadata) = {
        let _scratch = admission.scratch(4 * 64 * 1024)?;
        let (offset, length, metadata_offset) = read_vhdx_regions(&mut file)?;
        (
            offset,
            length,
            read_vhdx_metadata(&mut file, path, metadata_offset)?,
        )
    };
    let Metadata {
        block_size,
        virtual_size,
        parent,
    } = metadata;
    let mut backing_paths = vec![path.to_path_buf()];
    let parent = if let Some(parent_path) = parent {
        let reader = RawImageReader::open_with_depth(&parent_path, depth + 1, admission)?;
        backing_paths.extend(reader.backing_paths);
        Some(Box::new(reader.backend))
    } else {
        None
    };
    let bat = read_vhdx_bat(
        &mut file,
        bat_offset,
        bat_length,
        block_size,
        virtual_size,
        admission,
    )?;
    Ok(Some(RawImageReader {
        backend: Backend::Vhdx {
            file,
            path: path.to_path_buf(),
            block_size,
            chunk_ratio: (1u64 << 23) * 512 / block_size,
            virtual_size,
            bat,
            parent,
        },
        info: ReaderInfo {
            path: path.to_path_buf(),
            size: virtual_size,
            kind: "vhdx".into(),
        },
        cursor: 0,
        metrics: Default::default(),
        backing_paths,
    }))
}

fn read_vhdx_regions(file: &mut File) -> io::Result<(u64, u32, u64)> {
    let mut region = vec![0u8; 64 * 1024];
    file.seek(SeekFrom::Start(192 * 1024))?;
    file.read_exact(&mut region)?;
    if &region[..4] != b"regi" {
        return Err(invalid_data("invalid VHDX region table"));
    }
    let count = LittleEndian::read_u32(&region[8..]) as usize;
    let bat_guid = vhdx_guid(
        0x2dc27766,
        0xf623,
        0x4200,
        [0x9d, 0x64, 0x11, 0x5e, 0x9b, 0xfd, 0x4a, 0x08],
    );
    let metadata_guid = vhdx_guid(
        0x8b7ca206,
        0x4790,
        0x4b9a,
        [0xb8, 0xfe, 0x57, 0x5f, 0x05, 0x0f, 0x88, 0x6e],
    );
    let mut bat = None;
    let mut metadata = None;
    for entry in region[16..].as_chunks::<32>().0.iter().take(count) {
        let guid = &entry[..16];
        let offset = LittleEndian::read_u64(&entry[16..]);
        let length = LittleEndian::read_u32(&entry[24..]);
        if guid == bat_guid {
            bat = Some((offset, length));
        } else if guid == metadata_guid {
            metadata = Some(offset);
        }
    }
    let (bat_offset, bat_length) = bat.ok_or_else(|| invalid_data("VHDX BAT missing"))?;
    let metadata_offset = metadata.ok_or_else(|| invalid_data("VHDX metadata region missing"))?;
    Ok((bat_offset, bat_length, metadata_offset))
}

fn read_vhdx_metadata(file: &mut File, path: &Path, metadata_offset: u64) -> io::Result<Metadata> {
    let mut table = vec![0u8; 64 * 1024];
    file.seek(SeekFrom::Start(metadata_offset))?;
    file.read_exact(&mut table)?;
    if &table[..8] != b"metadata" {
        return Err(invalid_data("invalid VHDX metadata table"));
    }
    let count = usize::from(LittleEndian::read_u16(&table[10..]));
    let mut block_size = None;
    let mut virtual_size = None;
    let mut logical_sector = None;
    let mut parent = None;
    let parent_guid = vhdx_guid(
        0xa8d35f2d,
        0xb30b,
        0x454d,
        [0xab, 0xf7, 0xd3, 0xd8, 0x48, 0x34, 0xab, 0x00],
    );
    for entry in table[32..].as_chunks::<32>().0.iter().take(count) {
        let guid = &entry[..16];
        if guid
            == vhdx_guid(
                0xcaa16737,
                0xfa36,
                0x4d43,
                [0xb3, 0xb6, 0x33, 0xf0, 0xaa, 0x44, 0xe7, 0x6b],
            )
        {
            let params = read_vhdx_item::<8>(file, metadata_offset, entry)?;
            block_size = Some(u64::from(LittleEndian::read_u32(&params)));
        } else if guid
            == vhdx_guid(
                0x2fa54224,
                0xcd1b,
                0x4876,
                [0xb2, 0x11, 0x5d, 0xbe, 0xd8, 0x3b, 0xf4, 0xb8],
            )
        {
            virtual_size = Some(u64::from_le_bytes(read_vhdx_item(
                file,
                metadata_offset,
                entry,
            )?));
        } else if guid
            == vhdx_guid(
                0x8141bf1d,
                0xa96f,
                0x4709,
                [0xba, 0x47, 0xf2, 0x33, 0xa8, 0xfa, 0xab, 0x5f],
            )
        {
            logical_sector = Some(u32::from_le_bytes(read_vhdx_item(
                file,
                metadata_offset,
                entry,
            )?));
        } else if guid == parent_guid && parent.is_none() {
            let len = LittleEndian::read_u32(&entry[20..]) as usize;
            let mut payload = vec![0u8; len.min(64 * 1024)];
            file.seek(SeekFrom::Start(vhdx_item_offset(metadata_offset, entry)?))?;
            file.read_exact(&mut payload)?;
            let name = decode_vhdx_parent_name(&payload)
                .ok_or_else(|| invalid_data("VHDX parent locator does not contain a path"))?;
            parent = Some(resolve_image_parent_path(path, &name)?);
        }
    }
    let block_size = block_size.ok_or_else(|| invalid_data("VHDX file parameters missing"))?;
    let virtual_size = virtual_size.ok_or_else(|| invalid_data("VHDX virtual size missing"))?;
    if !matches!(logical_sector, Some(512) | Some(4096)) {
        return Err(invalid_data("VHDX logical sector size is invalid"));
    }
    if !(1 << 20..=256 << 20).contains(&block_size) || !block_size.is_power_of_two() {
        return Err(invalid_data("invalid VHDX block size"));
    }
    Ok(Metadata {
        block_size,
        virtual_size,
        parent,
    })
}

fn read_vhdx_item<const N: usize>(
    file: &mut File,
    metadata_offset: u64,
    entry: &[u8; 32],
) -> io::Result<[u8; N]> {
    if (LittleEndian::read_u32(&entry[20..]) as usize) < N {
        return Err(invalid_data("VHDX metadata item is too short"));
    }
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(vhdx_item_offset(metadata_offset, entry)?))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn vhdx_item_offset(metadata_offset: u64, entry: &[u8; 32]) -> io::Result<u64> {
    metadata_offset
        .checked_add(u64::from(LittleEndian::read_u32(&entry[16..])))
        .ok_or_else(|| invalid_data("VHDX metadata offset overflows u64"))
}

fn read_vhdx_bat(
    file: &mut File,
    bat_offset: u64,
    bat_length: u32,
    block_size: u64,
    virtual_size: u64,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<std::sync::Arc<[u64]>> {
    let data_blocks = virtual_size.div_ceil(block_size);
    let chunk_ratio = (1u64 << 23) * 512 / block_size;
    let bat_entries = data_blocks + data_blocks.saturating_sub(1) / chunk_ratio;
    let bat_bytes = bat_entries
        .checked_mul(std::mem::size_of::<u64>() as u64)
        .ok_or_else(|| invalid_data("VHDX BAT size overflows u64"))?;
    if bat_bytes > u64::from(bat_length) {
        return Err(invalid_data("VHDX BAT region is too small"));
    }
    if bat_bytes > MAX_VHDX_BAT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::OutOfMemory,
            "VHDX BAT exceeds reader capacity",
        ));
    }
    admission.table(bat_bytes)?;
    let _scratch = admission.scratch(bat_bytes * 2)?;
    let mut raw = vec![
        0u8;
        usize::try_from(bat_bytes)
            .map_err(|_| invalid_data("VHDX BAT size exceeds platform capacity"))?
    ];
    file.seek(SeekFrom::Start(bat_offset))?;
    file.read_exact(&mut raw)?;
    Ok(raw
        .as_chunks::<8>()
        .0
        .iter()
        .map(|value| u64::from_le_bytes(*value))
        .collect::<Vec<_>>()
        .into())
}
