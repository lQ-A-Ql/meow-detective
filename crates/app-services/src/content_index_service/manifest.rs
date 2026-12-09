use super::{ContentIndexError, ContentIndexSummary};
use sha2::{Digest, Sha256};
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
    hex::encode(Sha256::digest(format!("content-v6:{source}:{revision}")))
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
