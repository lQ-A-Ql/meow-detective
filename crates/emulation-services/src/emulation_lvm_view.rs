use evidence_access::storage_pools as pools;
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};

use evidence_access::datasource_service::normalize_lvm_uuid_for_match as normalize;
use evidence_access::storage_pools::LvmVolumePlan;
use evidence_access::storage_pools::{LvmPool, NativeLvRange, NativeLvReadTarget};
use evidence_core::EvidenceReader;
use evidence_emulation::{CowDisk, CowDiskView, EmulationError};

use crate::emulation_cow_reader::CowDiskReader;

pub fn open_registered_lvm_cow_view(
    descriptor: &std::path::Path,
    media: &BTreeMap<String, Arc<CowDisk>>,
) -> Result<Arc<CowDisk>, EmulationError> {
    let plan = pools::read_lvm_descriptor(descriptor).map_err(mapping_error)?;
    open_lvm_cow_view(&plan, media)
}

pub fn open_lvm_cow_view(
    plan: &LvmVolumePlan,
    media: &BTreeMap<String, Arc<CowDisk>>,
) -> Result<Arc<CowDisk>, EmulationError> {
    plan.validate().map_err(mapping_error)?;
    plan.source_snapshot.validate().map_err(mapping_error)?;
    let mut attached = BTreeMap::new();
    for (path, disk) in media {
        let path = std::path::Path::new(path).canonicalize()?;
        if attached.insert(path, disk.clone()).is_some() {
            return Err(EmulationError::InvalidMediaMapping(
                "a physical source is attached more than once",
            ));
        }
    }
    let disks = plan
        .sources
        .iter()
        .map(|source| {
            let path = std::path::Path::new(&source.source_path).canonicalize()?;
            attached
                .get(&path)
                .cloned()
                .ok_or(EmulationError::InvalidMediaMapping(
                    "an LVM physical source is not attached",
                ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let readers = disks
        .iter()
        .map(|disk| Box::new(CowDiskReader::new(disk.clone())) as Box<dyn EvidenceReader>)
        .collect();
    let pool = LvmPool::discover(
        readers,
        plan.sources.iter().map(|source| source.offset).collect(),
    )
    .map_err(mapping_error)?;
    let index = pool
        .volume_index(&plan.vg_uuid, &plan.lv_uuid)
        .map_err(mapping_error)?;
    if pool.volume_group().seqno != plan.vg_seqno
        || pool.list_volumes()[index].size_bytes != plan.logical_size
    {
        return Err(EmulationError::InvalidMediaMapping(
            "LVM version or logical length changed",
        ));
    }
    let by_uuid = plan
        .sources
        .iter()
        .zip(disks)
        .map(|(source, disk)| (normalize(&source.pv_uuid), disk))
        .collect::<BTreeMap<_, _>>();
    let ordered =
        pool.volume_group()
            .physical_volumes
            .iter()
            .map(|pv| {
                by_uuid.get(&normalize(&pv.uuid)).cloned().ok_or(
                    EmulationError::InvalidMediaMapping("an LVM physical UUID has no session disk"),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
    let writable = writable_dependencies(pool.volume_group(), index);
    Ok(Arc::new(CowDisk::from_view(Arc::new(LvmSessionView {
        pool: Mutex::new(pool),
        disks: ordered,
        index,
        length: plan.logical_size,
        writable,
    }))?))
}

struct LvmSessionView {
    pool: Mutex<LvmPool>,
    disks: Vec<Arc<CowDisk>>,
    index: usize,
    length: u64,
    writable: bool,
}

impl CowDiskView for LvmSessionView {
    fn len(&self) -> u64 {
        self.length
    }

    fn validate_read_scope(&self) -> Result<(), EmulationError> {
        for disk in &self.disks {
            disk.validate_read_scope()?;
        }
        Ok(())
    }

    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), EmulationError> {
        let result = (|| {
            self.validate_read_scope()?;
            let pool = self.pool.lock().map_err(|_| EmulationError::LockPoisoned)?;
            let mut reader = pool.open_volume(self.index).map_err(mapping_error)?;
            reader.seek(SeekFrom::Start(offset))?;
            reader.read_exact(buffer)?;
            self.validate_read_scope()
        })();
        if result.is_err() {
            buffer.fill(0);
        }
        result
    }

    fn write_all_at(&self, offset: u64, buffer: &[u8]) -> Result<(), EmulationError> {
        self.validate_read_scope()?;
        if !self.writable {
            return Err(mapping_error(
                "host edits require a linear or striped LVM mapping",
            ));
        }
        if buffer.len() > 16 * 1024 * 1024 {
            return Err(EmulationError::WriteTooLarge {
                requested: buffer.len(),
                maximum: 16 * 1024 * 1024,
            });
        }
        let pool = self.pool.lock().map_err(|_| EmulationError::LockPoisoned)?;
        let range = NativeLvRange::new(offset, buffer.len() as u64).map_err(mapping_error)?;
        range.validate(self.length).map_err(mapping_error)?;
        let plan = pool
            .plan_volume_read(self.index, range)
            .map_err(mapping_error)?;
        // Prove every target before the first write; sparse allocation needs guest metadata updates.
        for span in &plan.spans {
            let NativeLvReadTarget::PhysicalVolume {
                pv_index,
                source_range,
                ..
            } = &span.target
            else {
                return Err(mapping_error(
                    "host writes cannot allocate thin or sparse LVM blocks",
                ));
            };
            source_range
                .validate(
                    self.disks
                        .get(*pv_index)
                        .ok_or(EmulationError::ParentMismatch)?
                        .len(),
                )
                .map_err(mapping_error)?;
        }
        for span in plan.spans {
            let NativeLvReadTarget::PhysicalVolume {
                pv_index,
                source_range,
                ..
            } = span.target
            else {
                unreachable!("validated physical target");
            };
            let start = (span.logical_range.start - offset) as usize;
            let end = start + span.logical_range.length as usize;
            if let Err(error) =
                self.disks[pv_index].write_all_at(source_range.start, &buffer[start..end])
            {
                self.invalidate();
                return Err(error);
            }
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), EmulationError> {
        for disk in &self.disks {
            disk.flush()?;
        }
        Ok(())
    }
    fn is_poisoned(&self) -> bool {
        self.disks.iter().any(|disk| disk.is_poisoned())
    }
    fn invalidate(&self) {
        for disk in &self.disks {
            disk.invalidate();
        }
    }
}

fn mapping_error(error: impl std::fmt::Display) -> EmulationError {
    std::io::Error::new(std::io::ErrorKind::Unsupported, error.to_string()).into()
}

fn writable_dependencies(group: &pools::VolumeGroup, index: usize) -> bool {
    let mut pending = vec![index];
    let mut visited = std::collections::BTreeSet::new();
    while let Some(index) = pending.pop() {
        if !visited.insert(index) {
            continue;
        }
        let Some(volume) = group.logical_volumes.get(index) else {
            return false;
        };
        for segment in &volume.segments {
            if !matches!(
                segment.seg_type,
                pools::SegmentType::Linear | pools::SegmentType::Striped { .. }
            ) {
                return false;
            }
            for area in &segment.areas {
                if let pools::SegmentArea::LogicalVolume { name, .. } = area {
                    let Some(index) = group
                        .logical_volumes
                        .iter()
                        .position(|volume| &volume.name == name)
                    else {
                        return false;
                    };
                    pending.push(index);
                }
            }
        }
    }
    true
}
