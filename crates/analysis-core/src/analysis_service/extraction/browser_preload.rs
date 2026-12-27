use super::browser_lsa::{
    extend_prekeys_from_lsa_secrets, read_cng_chromekey_file, read_elevation_service, PrekeySeed,
};
use super::candidate_processing::read_candidate_bytes_with_progress;
use super::reader::{CandidateExtractionError, CandidateReadResult};
use crate::analysis_service::candidates::{
    normalize_evidence_path, EvidenceCandidate, PreparationCatalog,
};
use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::MAX_ANALYSIS_SOURCE_BYTES;
use artifacts_windows::dpapi::{
    decrypt_master_key_file, ChromiumDecryptor, ChromiumFamily, DecryptedMasterKey,
};
use artifacts_windows::registry::RegistryHiveSource;
use artifacts_windows::{extract_boot_key, extract_sam_fields};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;

use super::browser_catalog::locate_master_key_files;

const BROWSER_CONTEXT_READ_LIMIT: usize = 32 * 1024 * 1024;
type ChromeMaterials = (Option<Vec<u8>>, Option<Vec<u8>>);

#[derive(Clone, Copy)]
struct BrowserSourceScope<'a> {
    data_source_id: &'a str,
    partition: Option<usize>,
    registry: &'a super::registry_preload::RegistryPreloadContext,
}

/// Per-analysis browser key context built from evidence hives and Protect files.
pub(super) struct BrowserPreloadContext {
    decryptors: HashMap<(String, Option<usize>, String), ChromiumDecryptor>,
    read_failures: HashMap<(String, Option<usize>, String), String>,
    pub(super) warnings: Vec<String>,
}

impl BrowserPreloadContext {
    pub(super) fn empty() -> Self {
        Self {
            decryptors: HashMap::new(),
            read_failures: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    pub(super) fn decryptor_for(
        &self,
        candidate: &EvidenceCandidate,
    ) -> Option<&ChromiumDecryptor> {
        let root = chromium_user_data_root(&normalize_evidence_path(&candidate.path))?;
        self.decryptors.get(&(
            candidate.data_source_id.clone(),
            candidate.partition_index,
            root,
        ))
    }

    pub(super) fn dependency_read_failure(&self, candidate: &EvidenceCandidate) -> Option<&str> {
        if candidate.category != "BrowserHistory" {
            return None;
        }
        let normalized = normalize_evidence_path(&candidate.path);
        if !is_chromium_secret_store_path(&normalized) {
            return None;
        }
        let root = chromium_user_data_root(&normalized)?;
        self.read_failures
            .get(&(
                candidate.data_source_id.clone(),
                candidate.partition_index,
                root,
            ))
            .map(String::as_str)
    }
}

/// Build browser decryption contexts without making browser parsers aware of
/// databases, evidence readers, or registry layout.
pub(super) fn prepare_browser_preload(
    catalog: &PreparationCatalog,
    registry: &super::registry_preload::RegistryPreloadContext,
    candidates: &[EvidenceCandidate],
    cancel_token: &AtomicBool,
    manual_password: Option<&str>,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
) -> Result<BrowserPreloadContext, AnalysisServiceError> {
    let roots = browser_roots(candidates);
    if roots.is_empty() {
        return Ok(BrowserPreloadContext::empty());
    }

    let mut context = BrowserPreloadContext::empty();
    let scopes = roots
        .keys()
        .map(|(data_source_id, partition, _)| (data_source_id.clone(), *partition))
        .collect::<HashSet<_>>();
    for (data_source_id, partition) in scopes {
        let scoped_catalog = catalog.for_scope(&data_source_id, partition);
        let scoped_roots = roots
            .iter()
            .filter(|((source, candidate_partition, _), _)| {
                source == &data_source_id && *candidate_partition == partition
            })
            .map(|((_, _, root), _)| root.clone())
            .collect::<Vec<_>>();
        if let Err(error) = prepare_source_context(
            &scoped_catalog,
            BrowserSourceScope {
                data_source_id: &data_source_id,
                partition,
                registry,
            },
            scoped_roots.clone(),
            cancel_token,
            manual_password,
            file_reader,
            &mut context,
        ) {
            if matches!(error, AnalysisServiceError::Cancelled)
                || source_kernel::resources::ResourceError::find(&error).is_some()
            {
                return Err(error);
            }
            if matches!(
                error,
                AnalysisServiceError::Read(_) | AnalysisServiceError::Io(_)
            ) {
                for root in scoped_roots {
                    context
                        .read_failures
                        .insert((data_source_id.clone(), partition, root), error.to_string());
                }
            }
            context.warnings.push(format!(
                "browser DPAPI context for data source {data_source_id} was not available: {error}"
            ));
        }
    }
    Ok(context)
}

fn prepare_source_context(
    catalog: &PreparationCatalog,
    scope: BrowserSourceScope<'_>,
    roots: Vec<String>,
    cancel_token: &AtomicBool,
    manual_password: Option<&str>,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    context: &mut BrowserPreloadContext,
) -> Result<(), AnalysisServiceError> {
    let data_source_id = scope.data_source_id;
    let system = catalog
        .suffix(data_source_id, "/windows/system32/config/system")
        .ok_or_else(|| AnalysisServiceError::Other("SYSTEM hive was not found".to_string()))?;
    let sam = catalog
        .suffix(data_source_id, "/windows/system32/config/sam")
        .ok_or_else(|| AnalysisServiceError::Other("SAM hive was not found".to_string()))?;
    let boot_key =
        with_registry_locator(&system, scope.registry, cancel_token, file_reader, |hive| {
            extract_boot_key(hive)
        })?
        .ok_or_else(|| {
            AnalysisServiceError::Other("SYSTEM BootKey could not be derived".to_string())
        })?;
    let sam_info =
        with_registry_locator(&sam, scope.registry, cancel_token, file_reader, |hive| {
            extract_sam_fields(hive, "offline SAM", Some(boot_key))
        })?
        .map_err(|_| {
            AnalysisServiceError::Other("SAM user hashes could not be derived".to_string())
        })?;

    let (mut prekeys, user_nt_hashes) =
        super::browser_lsa::derive_sam_prekeys_with_password(sam_info, manual_password);
    extend_prekeys_from_lsa_secrets(
        catalog,
        data_source_id,
        &PrekeySeed {
            boot_key: &boot_key,
            user_nt_hashes: &user_nt_hashes,
            registry: scope.registry,
        },
        cancel_token,
        file_reader,
        &mut prekeys,
        &mut context.warnings,
    )?;
    if prekeys.is_empty() {
        return Err(AnalysisServiceError::Other(
            "no usable user DPAPI pre-key was derived".to_string(),
        ));
    }

    let master_keys =
        load_master_keys(catalog, data_source_id, &prekeys, cancel_token, file_reader)?;
    if master_keys.is_empty() {
        return Err(AnalysisServiceError::Other(
            "no DPAPI master key could be decrypted".to_string(),
        ));
    }

    install_profile_decryptors(
        catalog,
        scope,
        roots,
        &master_keys,
        cancel_token,
        file_reader,
        context,
    )
}

fn install_profile_decryptors(
    catalog: &PreparationCatalog,
    scope: BrowserSourceScope<'_>,
    roots: Vec<String>,
    master_keys: &[DecryptedMasterKey],
    cancel_token: &AtomicBool,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    context: &mut BrowserPreloadContext,
) -> Result<(), AnalysisServiceError> {
    let data_source_id = scope.data_source_id;
    // CNG and elevation-service bytes are only needed for Google Chrome's
    // PostProcessData schemes; read them lazily on the first Chrome root.
    let mut chrome_materials: Option<ChromeMaterials> = None;
    for root in roots {
        ensure_not_cancelled(cancel_token)?;
        let local_state_path = format!("{root}/local state");
        let Some(local_state) = catalog.suffix(data_source_id, &local_state_path) else {
            context.warnings.push(format!(
                "Chromium Local State was not found for profile root {root}"
            ));
            continue;
        };
        let local_state_bytes = match read_locator(&local_state, cancel_token, file_reader) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(error);
            }
        };
        let family = chromium_family_for_root(&root);
        let (cng_key_file, elevation_exe) = if family == ChromiumFamily::Chrome {
            if chrome_materials.is_none() {
                chrome_materials = Some((
                    read_cng_chromekey_file(catalog, data_source_id, cancel_token, file_reader)?,
                    read_elevation_service(
                        catalog,
                        data_source_id,
                        ChromiumFamily::Chrome,
                        cancel_token,
                        file_reader,
                    )?,
                ));
            }
            let materials = chrome_materials
                .as_ref()
                .expect("Chrome materials were initialized");
            (materials.0.as_deref(), materials.1.as_deref())
        } else {
            (None, None)
        };
        let decryptor = build_profile_decryptor(
            &root,
            &local_state_bytes,
            master_keys,
            family,
            cng_key_file,
            elevation_exe,
            &mut context.warnings,
        );
        if let Some(decryptor) = decryptor {
            context.decryptors.insert(
                (data_source_id.to_string(), scope.partition, root),
                decryptor,
            );
        }
    }
    Ok(())
}

/// Select the App-Bound unwrap chain for a Chromium user-data root.
fn chromium_family_for_root(root: &str) -> ChromiumFamily {
    if root.contains("/google/chrome/") {
        ChromiumFamily::Chrome
    } else if root.contains("/microsoft/edge/") {
        ChromiumFamily::Edge
    } else {
        ChromiumFamily::Chromium
    }
}

fn build_profile_decryptor(
    root: &str,
    local_state_bytes: &[u8],
    master_keys: &[DecryptedMasterKey],
    family: ChromiumFamily,
    cng_key_file: Option<&[u8]>,
    elevation_exe: Option<&[u8]>,
    warnings: &mut Vec<String>,
) -> Option<ChromiumDecryptor> {
    match ChromiumDecryptor::from_local_state_with_app_bound(
        local_state_bytes,
        master_keys,
        family,
        cng_key_file,
        elevation_exe,
    ) {
        Ok(decryptor) => {
            if let Some(error) = decryptor.app_bound_error() {
                warnings.push(format!(
                    "Chromium App-Bound unwrap failed for profile root {root}: {error}"
                ));
            }
            Some(decryptor)
        }
        Err(error) => {
            warnings.push(format!(
                "Chromium Local State could not be unwrapped for profile root {root}: {error}"
            ));
            None
        }
    }
}

fn load_master_keys(
    catalog: &PreparationCatalog,
    data_source_id: &str,
    prekeys: &[[u8; 20]],
    cancel_token: &AtomicBool,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
) -> Result<Vec<DecryptedMasterKey>, AnalysisServiceError> {
    let locators = locate_master_key_files(catalog, data_source_id);
    let mut recovered = HashMap::<String, DecryptedMasterKey>::new();
    for locator in locators {
        ensure_not_cancelled(cancel_token)?;
        let bytes = read_locator(&locator, cancel_token, file_reader)?;
        if let Ok(master_key) = decrypt_master_key_file(&bytes, prekeys) {
            recovered
                .entry(master_key.guid.to_ascii_lowercase())
                .or_insert(master_key);
        }
    }
    Ok(recovered.into_values().collect())
}

pub(super) fn read_locator(
    locator: &EvidenceCandidate,
    cancel_token: &AtomicBool,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
) -> Result<Vec<u8>, AnalysisServiceError> {
    let limit = if locator
        .path
        .to_ascii_lowercase()
        .contains("/microsoft/protect/")
    {
        BROWSER_CONTEXT_READ_LIMIT
    } else {
        MAX_ANALYSIS_SOURCE_BYTES
    };
    if locator.size > limit as u64 {
        return Err(AnalysisServiceError::Unsupported(
            "browser dependency exceeds its byte limit".into(),
        ));
    }
    let bytes =
        read_candidate_bytes_with_progress(locator, limit, cancel_token, file_reader, |_| {})
            .map_err(|error| match error {
                CandidateExtractionError::Cancelled => AnalysisServiceError::Cancelled,
                CandidateExtractionError::Resource(resource) => {
                    AnalysisServiceError::Io(resource.into_io())
                }
                CandidateExtractionError::Warning(warning) => AnalysisServiceError::Read(warning),
                CandidateExtractionError::CorruptInput(reason) => {
                    AnalysisServiceError::CorruptInput(reason)
                }
            })?;
    if bytes.len() as u64 != locator.size {
        return Err(AnalysisServiceError::Read(
            "browser dependency input was truncated or changed".into(),
        ));
    }
    Ok(bytes)
}

pub(super) fn with_registry_locator<T>(
    locator: &EvidenceCandidate,
    registry: &super::registry_preload::RegistryPreloadContext,
    cancel_token: &AtomicBool,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    process: impl FnOnce(&dyn RegistryHiveSource) -> T,
) -> Result<T, AnalysisServiceError> {
    ensure_not_cancelled(cancel_token)?;
    match registry.snapshot(locator) {
        Some(snapshot) => Ok(process(snapshot)),
        None => {
            let bytes = read_locator(locator, cancel_token, file_reader)?;
            Ok(process(&bytes))
        }
    }
}

fn browser_roots(candidates: &[EvidenceCandidate]) -> HashMap<(String, Option<usize>, String), ()> {
    candidates
        .iter()
        .filter_map(|candidate| {
            if candidate.encrypted {
                return None;
            }
            let normalized = normalize_evidence_path(&candidate.path);
            if !is_chromium_secret_store_path(&normalized) {
                return None;
            }
            chromium_user_data_root(&normalized).map(|root| {
                (
                    (
                        candidate.data_source_id.clone(),
                        candidate.partition_index,
                        root,
                    ),
                    (),
                )
            })
        })
        .collect()
}

fn is_chromium_secret_store_path(normalized: &str) -> bool {
    normalized.ends_with("/cookies") || normalized.ends_with("/login data")
}

fn chromium_user_data_root(normalized: &str) -> Option<String> {
    ["/google/chrome/user data/", "/microsoft/edge/user data/"]
        .iter()
        .find_map(|marker| {
            let position = normalized.find(marker)?;
            Some(normalized[..position + marker.len() - 1].to_string())
        })
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<(), AnalysisServiceError> {
    if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        Err(AnalysisServiceError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/extraction/browser_preload.rs"]
mod tests;
