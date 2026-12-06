use super::{CommandError, ContentIndexSummaryDto};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Manifest {
    pub source_revision: String,
    pub summary: ContentIndexSummaryDto,
    pub index_generation: String,
    pub build_id: String,
    pub index_opstamp: u64,
}

pub(super) fn fingerprint(source: &str, revision: &str) -> String {
    hex::encode(Sha256::digest(format!("content-v6:{source}:{revision}")))
}

pub(super) fn read(path: &Path) -> Result<Option<Manifest>, CommandError> {
    let file = match std::fs::File::open(path.join("content-coverage.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    if bytes.len() > 16384 {
        return Err(CommandError::parser(
            "Content index manifest exceeds its size limit",
        ));
    }
    Ok(Some(
        serde_json::from_slice(&bytes).map_err(CommandError::from_service_error)?,
    ))
}

pub(super) fn write(path: &Path, manifest: &Manifest) -> Result<(), CommandError> {
    let mut file = std::fs::File::create(path.join("content-coverage.json"))?;
    file.write_all(&serde_json::to_vec(manifest).map_err(CommandError::from_service_error)?)?;
    file.sync_all()?;
    Ok(())
}
