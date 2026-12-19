use std::path::Path;

use super::{linux_import::read_validated_manifest, Result};

pub struct LinuxManifestSummary {
    pub schema_version: u32,
    pub collected_at: String,
    pub manifest_digest: String,
    pub diagnostics: Vec<String>,
}

pub fn read_manifest_summary(
    case_root: &Path,
    import_set_id: &str,
) -> Result<LinuxManifestSummary> {
    let manifest = read_validated_manifest(case_root, import_set_id)?;
    let diagnostics = manifest.collection_diagnostics().collect();
    Ok(LinuxManifestSummary {
        schema_version: manifest.schema_version,
        collected_at: manifest.collected_at,
        manifest_digest: manifest.manifest_digest,
        diagnostics,
    })
}
