//! Native metadata observations for image backing members.
//!
//! NTFS/ReFS observations include the file's last USN when available so a
//! completed write can invalidate the observation even when timestamps collide.
//! Without USN the observation covers only metadata, and cannot match one that
//! captured a USN. A USN does not prove journal continuity or content immutability.
//! FAT/exFAT has no persistent change sequence; verification is read-window bound.
//! Snapshot capture also serves metadata sampling, so it and validation are quiet.
//! Missing USN is reported when a physical read scope admits its backing files.
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::physical_file_observation;
use std::{io, path::PathBuf, time::SystemTime};

type SnapshotMember = (PathBuf, u64, SystemTime, Option<SystemTime>, Vec<u8>);

#[cfg(windows)]
pub(crate) mod read_window;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SourceSnapshot(Vec<SnapshotMember>);
impl SourceSnapshot {
    pub fn paths(&self) -> impl Iterator<Item = &std::path::Path> {
        self.0.iter().map(|(path, ..)| path.as_path())
    }
    pub fn member_identities(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(|member| member.4.as_slice())
    }
    pub fn contains(&self, path: &std::path::Path) -> bool {
        self.member_length(path).is_some()
    }
    pub fn member_length(&self, path: &std::path::Path) -> Option<u64> {
        self.0
            .iter()
            .find_map(|(known, length, ..)| (known == path).then_some(*length))
    }
    pub fn merged(snapshots: &[Self]) -> Self {
        let mut members = std::collections::BTreeMap::new();
        for snapshot in snapshots {
            for (path, length, modified, created, identity) in &snapshot.0 {
                members.insert(
                    path.clone(),
                    (*length, *modified, *created, identity.clone()),
                );
            }
        }
        Self(
            members
                .into_iter()
                .map(|(path, (length, modified, created, identity))| {
                    (path, length, modified, created, identity)
                })
                .collect(),
        )
    }

    pub fn capture_images(
        sources: &[crate::datasource_service::LvmDiscoverySource],
    ) -> io::Result<Self> {
        let mut paths = std::collections::BTreeSet::new();
        for source in sources {
            match source.source_kind {
                domain::DataSourceKind::E01 => {
                    paths.extend(image_e01::existing_segment_paths(&source.source_path, 512)?)
                }
                domain::DataSourceKind::Raw => {
                    let (_, snapshot) = Self::capture_raw_image(&source.source_path)?;
                    paths.extend(snapshot.paths().map(PathBuf::from));
                }
                domain::DataSourceKind::AndroidSparse => {
                    paths.insert(source.source_path.canonicalize()?);
                }
                domain::DataSourceKind::MdRaid => {
                    let descriptor = crate::mdraid::read_mdraid_descriptor(&source.source_path)
                        .map_err(io::Error::other)?;
                    descriptor.source_snapshot.validate()?;
                    paths.insert(source.source_path.canonicalize()?);
                    paths.extend(descriptor.source_snapshot.paths().map(PathBuf::from));
                }
                domain::DataSourceKind::LvmLogicalVolume => {
                    let descriptor = crate::lvm::read_lvm_descriptor(&source.source_path)
                        .map_err(io::Error::other)?;
                    descriptor.source_snapshot.validate()?;
                    paths.insert(source.source_path.canonicalize()?);
                    paths.extend(descriptor.source_snapshot.paths().map(PathBuf::from));
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "source has no admitted immutable image snapshot",
                    ))
                }
            }
        }
        Self::capture(&paths.into_iter().collect::<Vec<_>>())
    }

    /// Observe the exact backing members of a RAW or virtual-disk reader.
    pub fn capture_raw_image(path: &std::path::Path) -> io::Result<(String, Self)> {
        super::factory::inspect_raw(path)
    }

    pub(crate) fn metadata_bytes(&self) -> u64 {
        (self.0.capacity() * std::mem::size_of::<SnapshotMember>()
            + self
                .0
                .iter()
                .map(|member| member.0.capacity() + member.4.capacity())
                .sum::<usize>()) as u64
    }
    pub fn metadata_identity(&self) -> String {
        let mut digest = Sha256::new();
        let mut members = self.0.iter().collect::<Vec<_>>();
        members.sort_by(|left, right| left.0.cmp(&right.0));
        for (path, length, modified, created, identity) in members {
            let path = path.as_os_str().as_encoded_bytes();
            digest.update((path.len() as u64).to_le_bytes());
            digest.update(path);
            digest.update(length.to_le_bytes());
            hash_time(&mut digest, *modified);
            digest.update([u8::from(created.is_some())]);
            if let Some(created) = created {
                hash_time(&mut digest, *created);
            }
            digest.update((identity.len() as u64).to_le_bytes());
            digest.update(identity);
        }
        format!("metadata-v2:{}", hex::encode(digest.finalize()))
    }
    pub fn capture(paths: &[PathBuf]) -> io::Result<Self> {
        paths
            .iter()
            .map(|path| {
                let path = path.canonicalize()?;
                let (metadata, identity) = physical_file_observation(&path)?;
                Ok((
                    path,
                    metadata.len(),
                    metadata.modified()?,
                    metadata.created().ok(),
                    identity,
                ))
            })
            .collect::<io::Result<Vec<_>>>()
            .map(Self)
    }
    pub fn validate(&self) -> io::Result<()> {
        for member in &self.0 {
            let observed = physical_file_observation(&member.0)?;
            validate_member(member, observed)?;
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn validate_member(
    (_, length, modified, created, identity): &SnapshotMember,
    (metadata, current_identity): (std::fs::Metadata, Vec<u8>),
) -> io::Result<()> {
    if metadata.len() != *length
        || metadata.modified()? != *modified
        || metadata.created().ok() != *created
        || current_identity != *identity
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source member changed since planning",
        ));
    }
    Ok(())
}

fn hash_time(digest: &mut Sha256, time: SystemTime) {
    let (before, duration) = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(duration) => (false, duration),
        Err(error) => (true, error.duration()),
    };
    digest.update([u8::from(before)]);
    digest.update(duration.as_secs().to_le_bytes());
    digest.update(duration.subsec_nanos().to_le_bytes());
}

#[cfg(test)]
#[path = "../../tests/unit/source_snapshot.rs"]
mod tests;
