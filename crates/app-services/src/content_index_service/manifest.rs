use super::{ContentIndexError, ContentIndexSummary};
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Manifest {
    pub source_revision: String,
    pub summary: ContentIndexSummary,
    pub index_generation: String,
    pub build_id: String,
    pub index_opstamp: u64,
}

pub(super) fn fingerprint(source: &str, revision: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"content-workspace-blake3-v1\0");
    hasher.update(&(source.len() as u64).to_le_bytes());
    hasher.update(source.as_bytes());
    hasher.update(revision.as_bytes());
    hasher.finalize().to_hex().to_string()
}

pub(super) fn read(path: &Path) -> Result<Option<Manifest>, ContentIndexError> {
    let file = match std::fs::File::open(path.join("content-coverage.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    if bytes.len() > 16384 {
        return Err(ContentIndexError::ManifestLimit);
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

pub(super) fn write(path: &Path, manifest: &Manifest) -> Result<(), ContentIndexError> {
    let mut file = std::fs::File::create(path.join("content-coverage.json"))?;
    file.write_all(&serde_json::to_vec(manifest)?)?;
    file.sync_all()?;
    Ok(())
}
