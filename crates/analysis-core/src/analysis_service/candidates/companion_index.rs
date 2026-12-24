use super::common::{normalize_evidence_path, EvidenceCandidate, EvidenceCompanion};
use super::identity::update_identity_field;
use crate::analysis_service::AnalysisServiceError;
use std::collections::{hash_map::Entry, HashMap};

#[derive(Default)]
pub(super) struct CompanionIndex(
    HashMap<(String, Option<usize>, String), Option<EvidenceCompanion>>,
);

impl CompanionIndex {
    pub(super) fn matches(path: &str) -> bool {
        let path = normalize_evidence_path(path);
        [".log1", ".log2", "-wal", "-shm"]
            .iter()
            .any(|suffix| path.ends_with(suffix))
    }

    pub(super) fn insert(
        &mut self,
        source: &str,
        partition: Option<usize>,
        companion: EvidenceCompanion,
    ) {
        let key = (
            source.to_string(),
            partition,
            normalize_evidence_path(&companion.path),
        );
        match self.0.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(Some(companion));
            }
            Entry::Occupied(mut entry) => {
                entry.insert(None);
            }
        }
    }

    pub(super) fn attach(
        &self,
        candidate: &mut EvidenceCandidate,
    ) -> Result<(), AnalysisServiceError> {
        let (domain, suffixes): (&[u8], &[&str]) = match candidate.category.as_str() {
            "Registry" => (b"registry-page-log-input-blake3-v1", &[".log1", ".log2"]),
            "BrowserHistory" => (b"browser-sqlite-input-blake3-v1", &["-wal", "-shm"]),
            _ => return Ok(()),
        };
        let mut identity = None;
        let path = normalize_evidence_path(&candidate.path);
        for suffix in suffixes {
            let key = (
                candidate.data_source_id.clone(),
                candidate.partition_index,
                format!("{path}{suffix}"),
            );
            let Some(companion) = self.0.get(&key) else {
                continue;
            };
            let companion = companion.as_ref().ok_or_else(|| {
                AnalysisServiceError::InvalidInput("analysis companion path is ambiguous".into())
            })?;
            let hasher = identity.get_or_insert_with(|| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(domain);
                update_identity_field(&mut hasher, candidate.content_identity.as_bytes());
                hasher
            });
            update_identity_field(hasher, suffix.as_bytes());
            update_identity_field(hasher, companion.content_identity.as_bytes());
            candidate.companions.push(companion.clone());
        }
        if let Some(identity) = identity {
            candidate.content_identity = format!("blake3:{}", identity.finalize().to_hex());
        }
        Ok(())
    }
}
