use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

use domain::{FileEntry, FileEntryId};
use evidence_access::file_service::{read_file_bytes_for_case, SourceReadContext};

use super::{
    helpers::{normalized_path, pve_qemu_vm_id},
    resources::Resources,
};
use crate::cluster_service::{
    kubernetes_identity::parse_certificate_metadata,
    kubernetes_inventory::KubernetesMemberArtifactInventory, parse_kubernetes_audit_log,
    KubernetesArtifactKind, Result,
};

#[derive(Default)]
pub(super) struct Configuration {
    pub clusters: Vec<Members>,
    pub authorities: BTreeSet<String>,
    pub virtual_machines: BTreeMap<String, Machine>,
    pub ceph_stores: BTreeMap<String, String>,
    pub resources: Resources,
}

#[derive(serde::Deserialize)]
pub(super) struct Members {
    pub nodename: String,
    pub cluster: Cluster,
    pub nodelist: BTreeMap<String, Node>,
}

#[derive(serde::Deserialize)]
pub(super) struct Cluster {
    pub name: String,
    pub version: u64,
}

#[derive(serde::Deserialize)]
pub(super) struct Node {
    pub id: u64,
}

pub(super) struct Machine {
    pub digest: String,
    pub drives: BTreeMap<String, String>,
}

impl Configuration {
    pub fn read(
        &mut self,
        reader: &mut SourceReadContext<'_>,
        files: &[FileEntry],
        inventory: &KubernetesMemberArtifactInventory,
        budget: &mut u64,
        cancel: &AtomicBool,
    ) -> Result<()> {
        for file in files {
            let path = normalized_path(&file.path);
            if !file.is_file() || file.deleted || file.encrypted {
                continue;
            }
            let members = path.ends_with("/etc/pve/.members");
            let authority = path.ends_with("/etc/pve/pve-root-ca.pem");
            let ceph = path.contains("/etc/pve/priv/ceph/") && path.ends_with(".conf");
            if !(members || authority || ceph || pve_qemu_vm_id(&path).is_some()) {
                continue;
            }
            let Some(bytes) = read(reader, &file.id, file.size.unwrap_or(0), budget, cancel)?
            else {
                continue;
            };
            if members {
                if let Ok(value) = serde_json::from_slice(&bytes) {
                    self.clusters.push(value);
                }
            } else if authority {
                if let Some(cert) = std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(parse_certificate_metadata)
                    .filter(|cert| cert.is_ca_hint)
                {
                    self.authorities.insert(cert.sha256_fingerprint);
                }
            } else if ceph {
                let mut ini = configparser::ini::Ini::new();
                if let Ok(text) = String::from_utf8(bytes) {
                    if ini.read(text).is_ok() {
                        if let Some(id) = ini
                            .get("global", "fsid")
                            .and_then(|v| uuid::Uuid::parse_str(&v).ok())
                            .filter(|id| !id.is_nil())
                        {
                            self.ceph_stores
                                .insert(file.name.trim_end_matches(".conf").into(), id.to_string());
                        }
                    }
                }
            } else if let Some(vm) = machine(&bytes) {
                self.virtual_machines.insert(file.id.0.clone(), vm);
            }
        }
        for artifact in &inventory.artifacts {
            if artifact.kind != KubernetesArtifactKind::AuditLog || artifact.deleted {
                continue;
            }
            if artifact.encrypted {
                self.resources.mark_incomplete();
                continue;
            }
            let Some(bytes) = read(reader, &artifact.file_id, artifact.size, budget, cancel)?
            else {
                self.resources.mark_incomplete();
                continue;
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                self.resources.mark_incomplete();
                continue;
            };
            let Ok(audit) = parse_kubernetes_audit_log(text) else {
                self.resources.mark_incomplete();
                continue;
            };
            if audit.truncated || audit.invalid_lines > 0 {
                self.resources.mark_incomplete();
            }
            self.resources.observe(&artifact.file_id.0, &audit.events);
        }
        Ok(())
    }

    pub fn storage_reference(
        &self,
        volume: &str,
    ) -> Option<domain::investigation::StorageReference> {
        let (store, image) = volume.split_once(':')?;
        let fsid = self.ceph_stores.get(store)?;
        Some(domain::investigation::StorageReference::Rbd {
            fsid: fsid.clone(),
            pool: None,
            image: image.into(),
        })
    }
}

fn read(
    reader: &mut SourceReadContext<'_>,
    id: &FileEntryId,
    size: u64,
    budget: &mut u64,
    cancel: &AtomicBool,
) -> Result<Option<Vec<u8>>> {
    evidence_core::reader::check_read_control(cancel, None)?;
    if size == 0 || size > *budget {
        return Ok(None);
    }
    *budget -= size;
    let bytes = read_file_bytes_for_case(reader, id, 0, size as u32)?;
    Ok((bytes.len() as u64 == size).then_some(bytes))
}

fn machine(bytes: &[u8]) -> Option<Machine> {
    let mut config = configparser::ini::Ini::new_cs();
    let entries = config
        .read(std::str::from_utf8(bytes).ok()?.to_owned())
        .ok()?;
    let mut drives = BTreeMap::new();
    for (key, value) in entries.get("default")? {
        if ["scsi", "sata", "virtio", "ide"].iter().any(|prefix| {
            key.strip_prefix(prefix)
                .is_some_and(|n| n.parse::<u16>().is_ok())
        }) {
            if let Some(drive) = value.as_deref().and_then(|v| v.split(',').next()) {
                if drive.len() <= 256
                    && drive.split_once(':').is_some_and(|(store, image)| {
                        !store.is_empty() && !image.is_empty() && !image.contains(':')
                    })
                    && drive
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
                {
                    drives.insert(key.clone(), drive.to_owned());
                }
            }
        }
    }
    Some(Machine {
        digest: blake3::hash(bytes).to_hex().to_string(),
        drives,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster_service/topology_configuration.rs"]
mod tests;
