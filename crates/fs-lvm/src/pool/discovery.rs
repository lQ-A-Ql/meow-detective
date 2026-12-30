use super::mapping::resolve_pv_mapping;
use super::{DiscoveredPv, LvmPool, SharedReader};
use crate::error::{LvmError, Result};
use crate::metadata::VolumeGroup;
use crate::{label, metadata, read_plan::NativeLvReadPlanLimits, segment};
use evidence_core::EvidenceReader;
use std::sync::{Arc, Mutex, MutexGuard};

impl super::LvmPoolPlan {
    pub fn reopen(
        &self,
        readers: Vec<Box<dyn EvidenceReader>>,
        pv_offsets: Vec<u64>,
    ) -> Result<LvmPool> {
        if readers.is_empty() || readers.len() != pv_offsets.len() {
            return Err(LvmError::MetadataParseError {
                line: 0,
                message: "LVM reopen requires one reader per physical coordinate".into(),
            });
        }
        let entries = discover_physical_volumes(readers, pv_offsets)?;
        let mut device_readers = Vec::new();
        let mut pv_data_sizes = Vec::new();
        for pv in &self.volume_group.physical_volumes {
            let mut matching = entries
                .iter()
                .filter(|entry| lvm_uuid_matches(&entry.label.pv_uuid, &pv.uuid));
            let entry = matching
                .next()
                .ok_or_else(|| LvmError::MissingPhysicalVolumeReader {
                    pv_name: pv.name.clone(),
                    pv_uuid: pv.uuid.clone(),
                })?;
            if matching.next().is_some() {
                return Err(LvmError::MetadataParseError {
                    line: 0,
                    message: "LVM reopen found duplicate physical identities".into(),
                });
            }
            let mapping = resolve_pv_mapping(pv, entry)?;
            if !self
                .pv_start_offsets
                .contains(&(mapping.name.clone(), mapping.start_offset))
                || !self
                    .pv_data_offsets
                    .contains(&(mapping.name.clone(), mapping.data_offset))
            {
                return Err(LvmError::MetadataParseError {
                    line: 0,
                    message: "LVM reopen physical mapping changed".into(),
                });
            }
            device_readers.push(entry.reader.clone());
            pv_data_sizes.push(mapping.data_size);
        }
        segment::validate_direct_metadata(
            &self.volume_group,
            &self.pv_data_offsets,
            &pv_data_sizes,
            NativeLvReadPlanLimits::STANDARD,
        )?;
        Ok(LvmPool {
            metadata: self.clone(),
            device_readers,
        })
    }
}

impl LvmPool {
    pub fn discover(readers: Vec<Box<dyn EvidenceReader>>, pv_offsets: Vec<u64>) -> Result<Self> {
        if readers.is_empty() || readers.len() != pv_offsets.len() {
            return Err(LvmError::MetadataParseError {
                line: 0,
                message: "readers and pv_offsets must be non-empty and same length".to_string(),
            });
        }

        let pv_entries = discover_physical_volumes(readers, pv_offsets)?;
        let (mut volume_group, mut warnings) = select_volume_group(&pv_entries)?;
        let mut device_readers = Vec::with_capacity(volume_group.physical_volumes.len());
        let mut mappings = Vec::with_capacity(volume_group.physical_volumes.len());

        let mut missing = Vec::new();
        for pv_meta in &volume_group.physical_volumes {
            let Some(matched) = pv_entries
                .iter()
                .find(|entry| lvm_uuid_matches(&entry.label.pv_uuid, &pv_meta.uuid))
            else {
                missing.push((pv_meta.name.clone(), pv_meta.uuid.clone()));
                continue;
            };
            mappings.push(resolve_pv_mapping(pv_meta, matched)?);
            device_readers.push(matched.reader.clone());
        }
        if let Some((pv_name, pv_uuid)) = missing.first() {
            let available = mappings.iter().map(|m| m.name.as_str()).collect();
            let volumes = volume_group.available_volumes(&available);
            volume_group
                .logical_volumes
                .retain(|lv| volumes.contains(&lv.name));
            if !volume_group
                .logical_volumes
                .iter()
                .any(|lv| lv.is_visible())
            {
                return Err(LvmError::MissingPhysicalVolumeReader {
                    pv_name: pv_name.clone(),
                    pv_uuid: pv_uuid.clone(),
                });
            }
            volume_group
                .physical_volumes
                .retain(|pv| available.contains(pv.name.as_str()));
            for (name, uuid) in missing {
                warnings.push(format!("Missing physical volume {name} ({uuid})"));
            }
        }

        let pv_start_offsets = mappings
            .iter()
            .map(|mapping| (mapping.name.clone(), mapping.start_offset))
            .collect::<Vec<_>>();
        let pv_data_offsets = mappings
            .iter()
            .map(|mapping| (mapping.name.clone(), mapping.data_offset))
            .collect::<Vec<_>>();
        let pv_data_sizes = mappings
            .iter()
            .map(|mapping| mapping.data_size)
            .collect::<Vec<_>>();
        segment::validate_direct_metadata(
            &volume_group,
            &pv_data_offsets,
            &pv_data_sizes,
            NativeLvReadPlanLimits::STANDARD,
        )?;

        Ok(Self {
            metadata: super::LvmPoolPlan {
                volume_group: Arc::new(volume_group),
                pv_start_offsets: Arc::new(pv_start_offsets),
                pv_data_offsets: Arc::new(pv_data_offsets),
                warnings: Arc::new(warnings),
            },
            device_readers,
        })
    }
}

fn discover_physical_volumes(
    readers: Vec<Box<dyn EvidenceReader>>,
    pv_offsets: Vec<u64>,
) -> Result<Vec<DiscoveredPv>> {
    readers
        .into_iter()
        .zip(pv_offsets)
        .map(|(reader, pv_offset)| {
            let reader = Arc::new(Mutex::new(reader));
            let label = {
                let mut guard = lock_pv_reader(&reader)?;
                label::parse_pv_label(&mut **guard, pv_offset)?
            };
            Ok(DiscoveredPv {
                reader,
                label,
                pv_offset,
            })
        })
        .collect()
}

fn select_volume_group(entries: &[DiscoveredPv]) -> Result<(VolumeGroup, Vec<String>)> {
    let mut metadata_candidates = Vec::new();
    let mut candidates: Vec<VolumeGroupIdentity> = Vec::new();
    let mut first_fatal_error = None;
    for entry in entries {
        if entry.label.metadata_areas.is_empty() {
            continue;
        }
        let mut reader = lock_pv_reader(&entry.reader)?;
        let candidate = match metadata::parse_metadata_from_regions(
            &mut *reader,
            &entry.label.metadata_areas,
            entry.pv_offset,
        ) {
            Ok(candidate) => candidate,
            Err(LvmError::MetadataParseError { .. })
            | Err(LvmError::MdaCrcMismatch { .. })
            | Err(LvmError::MetadataCrcMismatch { .. }) => continue,
            Err(error @ LvmError::FatalMetadataParseError { .. }) => {
                if first_fatal_error.is_none() {
                    first_fatal_error = Some(error);
                }
                continue;
            }
            Err(error) => return Err(error),
        };
        remember_identity(&mut candidates, &candidate);
        metadata_candidates.push(candidate);
    }
    match metadata::select_committed_metadata(&metadata_candidates)? {
        Some(volume_group) => {
            let warnings = multi_vg_warnings(&candidates, volume_group);
            Ok((volume_group.clone(), warnings))
        }
        None => match first_fatal_error {
            Some(error) => Err(error),
            None => Err(LvmError::MetadataParseError {
                line: 0,
                message: "no valid metadata copy found on supplied physical volumes".to_string(),
            }),
        },
    }
}

struct VolumeGroupIdentity {
    name: String,
    id: String,
    seqno: u64,
}

fn remember_identity(candidates: &mut Vec<VolumeGroupIdentity>, volume_group: &VolumeGroup) {
    if let Some(known) = candidates
        .iter_mut()
        .find(|known| known.name == volume_group.name && known.id == volume_group.id)
    {
        known.seqno = known.seqno.max(volume_group.seqno);
        return;
    }
    candidates.push(VolumeGroupIdentity {
        name: volume_group.name.clone(),
        id: volume_group.id.clone(),
        seqno: volume_group.seqno,
    });
}

fn multi_vg_warnings(candidates: &[VolumeGroupIdentity], selected: &VolumeGroup) -> Vec<String> {
    if candidates.len() <= 1 {
        return Vec::new();
    }
    let ignored = candidates
        .iter()
        .filter(|candidate| candidate.name != selected.name || candidate.id != selected.id)
        .map(|candidate| {
            format!(
                "'{}' (id={}, seqno={})",
                candidate.name, candidate.id, candidate.seqno
            )
        })
        .collect::<Vec<_>>();
    vec![format!(
        "multiple volume groups found on supplied physical volumes; selected '{}' (id={}, seqno={}); ignored: {}",
        selected.name,
        selected.id,
        selected.seqno,
        ignored.join(", ")
    )]
}

fn lock_pv_reader(reader: &SharedReader) -> Result<MutexGuard<'_, Box<dyn EvidenceReader>>> {
    reader.lock().map_err(|_| LvmError::MetadataParseError {
        line: 0,
        message: "physical volume reader lock poisoned".to_string(),
    })
}

fn lvm_uuid_matches(label_uuid: &str, metadata_uuid: &str) -> bool {
    let normalize = |uuid: &str| {
        uuid.trim()
            .chars()
            .filter(|character| *character != '-')
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let label = normalize(label_uuid);
    let metadata = normalize(metadata_uuid);
    !label.is_empty() && label == metadata
}
