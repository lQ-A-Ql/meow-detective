use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::structure::canonical_blake3;

pub const EXTERNAL_EVIDENCE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalEvidenceProvider {
    Aws,
    Azure,
    Gcp,
    Kubernetes,
    Generic,
}

impl ExternalEvidenceProvider {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Aws => "aws",
            Self::Azure => "azure",
            Self::Gcp => "gcp",
            Self::Kubernetes => "kubernetes",
            Self::Generic => "generic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalEvidenceKind {
    CloudTrail,
    AzureActivity,
    GcpAudit,
    KubernetesAudit,
    EtcdSnapshot,
    VolumeSnapshot,
    ObjectVersion,
}

impl ExternalEvidenceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CloudTrail => "cloud_trail",
            Self::AzureActivity => "azure_activity",
            Self::GcpAudit => "gcp_audit",
            Self::KubernetesAudit => "kubernetes_audit",
            Self::EtcdSnapshot => "etcd_snapshot",
            Self::VolumeSnapshot => "volume_snapshot",
            Self::ObjectVersion => "object_version",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalEvidenceMode {
    OfflineExport,
    OnlineConnector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalAcquisitionContext {
    pub tenant: Option<String>,
    pub account: Option<String>,
    pub subscription: Option<String>,
    pub project: Option<String>,
    pub region: Option<String>,
    pub zone: Option<String>,
    pub request_id: Option<String>,
    pub export_id: Option<String>,
    pub collector_id: String,
    pub collector_version: String,
    pub acquired_at: String,
    pub observed_from: Option<String>,
    pub observed_until: Option<String>,
    pub retention_until: Option<String>,
    pub original_timezone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalEvidenceSignature {
    pub algorithm: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalEvidenceMember {
    pub ordinal: u32,
    pub locator: String,
    pub object_version: Option<String>,
    pub generation: Option<String>,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub blake3: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalEvidenceManifest {
    pub schema_version: u32,
    pub set_id: String,
    pub provider: ExternalEvidenceProvider,
    pub kind: ExternalEvidenceKind,
    pub mode: ExternalEvidenceMode,
    pub context: ExternalAcquisitionContext,
    pub members: Vec<ExternalEvidenceMember>,
    pub signature: Option<ExternalEvidenceSignature>,
    pub manifest_blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalEvidenceSetSummary {
    pub case_id: String,
    pub set_id: String,
    pub provider: ExternalEvidenceProvider,
    pub kind: ExternalEvidenceKind,
    pub state: String,
    pub manifest_blake3: String,
    pub member_count: u32,
    pub created_at: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExternalEvidenceError {
    #[error("external evidence manifest schema is unsupported")]
    UnsupportedSchema,
    #[error("online evidence connectors are not available in this build")]
    OnlineConnectorUnsupported,
    #[error("external evidence manifest field is invalid: {0}")]
    InvalidField(&'static str),
    #[error("external evidence manifest digest does not match its content")]
    DigestMismatch,
    #[error("external evidence manifest belongs to another case")]
    CaseMismatch,
}

impl ExternalEvidenceManifest {
    pub fn sealed_for_case(mut self, case_id: &str) -> Result<Self, ExternalEvidenceError> {
        self.validate_fields(case_id)?;
        self.manifest_blake3 = String::new();
        self.manifest_blake3 = self.compute_digest()?;
        Ok(self)
    }

    pub fn validate_for_case(&self, case_id: &str) -> Result<(), ExternalEvidenceError> {
        self.validate_fields(case_id)?;
        if self.manifest_blake3.is_empty() {
            return Err(ExternalEvidenceError::InvalidField("manifest_blake3"));
        }
        validate_digest(&self.manifest_blake3, "manifest blake3")?;
        if self.compute_digest()? != self.manifest_blake3 {
            return Err(ExternalEvidenceError::DigestMismatch);
        }
        Ok(())
    }

    fn validate_fields(&self, case_id: &str) -> Result<(), ExternalEvidenceError> {
        if self.schema_version != EXTERNAL_EVIDENCE_SCHEMA_VERSION {
            return Err(ExternalEvidenceError::UnsupportedSchema);
        }
        if self.mode == ExternalEvidenceMode::OnlineConnector {
            return Err(ExternalEvidenceError::OnlineConnectorUnsupported);
        }
        validate_token(&self.set_id, "set_id", 256)?;
        if case_id.trim().is_empty() {
            return Err(ExternalEvidenceError::CaseMismatch);
        }
        validate_context(&self.context)?;
        if self.members.is_empty() || self.members.len() > 65_536 {
            return Err(ExternalEvidenceError::InvalidField("members"));
        }
        if !provider_accepts_kind(self.provider, self.kind) {
            return Err(ExternalEvidenceError::InvalidField("provider and kind"));
        }
        let mut locators = BTreeSet::new();
        for (expected, member) in self.members.iter().enumerate() {
            if member.ordinal != expected as u32 {
                return Err(ExternalEvidenceError::InvalidField("member ordinal"));
            }
            validate_locator(&member.locator)?;
            if !locators.insert(&member.locator) {
                return Err(ExternalEvidenceError::InvalidField("duplicate locator"));
            }
            if let Some(value) = &member.sha256 {
                validate_digest(value, "member sha256")?;
            }
            if let Some(value) = &member.blake3 {
                validate_digest(value, "member blake3")?;
            }
        }
        if let Some(signature) = &self.signature {
            validate_token(&signature.algorithm, "signature algorithm", 128)?;
            validate_digest(&signature.digest, "signature digest")?;
        }
        Ok(())
    }

    pub fn compute_digest(&self) -> Result<String, ExternalEvidenceError> {
        let mut unsigned = self.clone();
        unsigned.manifest_blake3.clear();
        canonical_blake3("external-evidence-manifest-v1", &unsigned)
            .map_err(|_| ExternalEvidenceError::InvalidField("manifest"))
    }
}

fn validate_context(context: &ExternalAcquisitionContext) -> Result<(), ExternalEvidenceError> {
    validate_token(&context.collector_id, "collector_id", 256)?;
    validate_token(&context.collector_version, "collector_version", 128)?;
    validate_token(&context.acquired_at, "acquired_at", 128)?;
    for value in [
        &context.tenant,
        &context.account,
        &context.subscription,
        &context.project,
        &context.region,
        &context.zone,
        &context.request_id,
        &context.export_id,
        &context.observed_from,
        &context.observed_until,
        &context.retention_until,
        &context.original_timezone,
    ]
    .into_iter()
    .flatten()
    {
        validate_token(value, "acquisition context", 512)?;
    }
    Ok(())
}

fn validate_locator(value: &str) -> Result<(), ExternalEvidenceError> {
    let Some((scheme, _)) = value.split_once("://") else {
        return Err(ExternalEvidenceError::InvalidField("locator"));
    };
    if value.trim().is_empty()
        || value.len() > 2048
        || value.chars().any(char::is_control)
        || value.contains('\\')
        || !matches!(
            scheme,
            "s3" | "azure" | "gs" | "k8s" | "snapshot" | "object"
        )
    {
        return Err(ExternalEvidenceError::InvalidField("locator"));
    }
    Ok(())
}

fn provider_accepts_kind(provider: ExternalEvidenceProvider, kind: ExternalEvidenceKind) -> bool {
    match provider {
        ExternalEvidenceProvider::Aws => {
            matches!(
                kind,
                ExternalEvidenceKind::CloudTrail
                    | ExternalEvidenceKind::VolumeSnapshot
                    | ExternalEvidenceKind::ObjectVersion
            )
        }
        ExternalEvidenceProvider::Azure => {
            matches!(
                kind,
                ExternalEvidenceKind::AzureActivity
                    | ExternalEvidenceKind::VolumeSnapshot
                    | ExternalEvidenceKind::ObjectVersion
            )
        }
        ExternalEvidenceProvider::Gcp => {
            matches!(
                kind,
                ExternalEvidenceKind::GcpAudit
                    | ExternalEvidenceKind::VolumeSnapshot
                    | ExternalEvidenceKind::ObjectVersion
            )
        }
        ExternalEvidenceProvider::Kubernetes => {
            matches!(
                kind,
                ExternalEvidenceKind::KubernetesAudit
                    | ExternalEvidenceKind::EtcdSnapshot
                    | ExternalEvidenceKind::VolumeSnapshot
                    | ExternalEvidenceKind::ObjectVersion
            )
        }
        ExternalEvidenceProvider::Generic => true,
    }
}

fn validate_token(
    value: &str,
    field: &'static str,
    max: usize,
) -> Result<(), ExternalEvidenceError> {
    if value.trim().is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(ExternalEvidenceError::InvalidField(field));
    }
    Ok(())
}

fn validate_digest(value: &str, field: &'static str) -> Result<(), ExternalEvidenceError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ExternalEvidenceError::InvalidField(field));
    }
    Ok(())
}
