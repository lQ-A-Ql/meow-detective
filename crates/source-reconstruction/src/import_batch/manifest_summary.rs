use std::path::Path;

use super::{plan::read_validated_manifest, Result};

pub struct ManifestSummary {
    pub manifest_digest: String,
    pub diagnostics: Vec<String>,
}

pub fn read_manifest_summary(case_root: &Path, import_set_id: &str) -> Result<ManifestSummary> {
    let manifest = read_validated_manifest(case_root, import_set_id)?;
    let diagnostics = manifest.collection_diagnostics().collect();
    Ok(ManifestSummary {
        manifest_digest: manifest.manifest_digest,
        diagnostics,
    })
}
