use domain::external_evidence::{ExternalEvidenceManifest, ExternalEvidenceSetSummary};
use rusqlite::params;

use crate::repositories::{AuditAction, AuditRepo};
use crate::{CaseReadAccess, CaseWriteTx, DbError, DbResult};

pub struct ExternalEvidenceRepo<'a> {
    tx: &'a rusqlite::Connection,
}

impl<'a> ExternalEvidenceRepo<'a> {
    pub fn new(tx: &'a CaseWriteTx<'_>) -> Self {
        Self {
            tx: tx.transaction(),
        }
    }

    pub fn from_session(session: &'a (impl CaseReadAccess + ?Sized)) -> Self {
        Self {
            tx: crate::session::read_conn(session),
        }
    }

    pub fn insert(
        &self,
        case_id: &str,
        manifest: &ExternalEvidenceManifest,
    ) -> DbResult<ExternalEvidenceSetSummary> {
        let payload =
            serde_json::to_string(manifest).map_err(|error| DbError::System(error.to_string()))?;
        let context = &manifest.context;
        let state = if manifest
            .members
            .iter()
            .all(|member| member.sha256.is_some() || member.blake3.is_some())
        {
            "verified"
        } else {
            "partial"
        };
        self.tx.execute(
            "INSERT INTO external_evidence_sets (
                id,case_id,provider,evidence_kind,collection_mode,tenant,account,
                subscription,project,region,zone,request_id,export_id,collector_id,
                collector_version,acquired_at,observed_from,observed_until,retention_until,
                original_timezone,manifest_blake3,manifest_json,state
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,
                       ?15,?16,?17,?18,?19,?20,?21,?22,?23)",
            params![
                manifest.set_id,
                case_id,
                manifest.provider.as_str(),
                manifest.kind.as_str(),
                "offline_export",
                context.tenant,
                context.account,
                context.subscription,
                context.project,
                context.region,
                context.zone,
                context.request_id,
                context.export_id,
                context.collector_id,
                context.collector_version,
                context.acquired_at,
                context.observed_from,
                context.observed_until,
                context.retention_until,
                context.original_timezone,
                manifest.manifest_blake3,
                payload,
                state,
            ],
        )?;
        for member in &manifest.members {
            self.tx.execute(
                "INSERT INTO external_evidence_members (
                    case_id,set_id,ordinal,locator,object_version,generation,size_bytes,sha256,blake3
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    case_id,
                    manifest.set_id,
                    member.ordinal,
                    member.locator,
                    member.object_version,
                    member.generation,
                    member.size_bytes,
                    member.sha256,
                    member.blake3,
                ],
            )?;
        }
        AuditRepo::<crate::ReadWrite>::from_conn(self.tx).log_in_transaction_raw(
            self.tx,
            Some(case_id),
            "system",
            &AuditAction::ExternalEvidenceRegister,
            Some(&manifest.set_id),
            &serde_json::json!({
                "provider": manifest.provider.as_str(),
                "kind": manifest.kind.as_str(),
                "memberCount": manifest.members.len(),
                "manifestBlake3": manifest.manifest_blake3,
                "state": state,
            })
            .to_string(),
        )?;
        Ok(ExternalEvidenceSetSummary {
            case_id: case_id.into(),
            set_id: manifest.set_id.clone(),
            provider: manifest.provider,
            kind: manifest.kind,
            state: state.into(),
            manifest_blake3: manifest.manifest_blake3.clone(),
            member_count: manifest.members.len() as u32,
            created_at: self.tx.query_row(
                "SELECT created_at FROM external_evidence_sets WHERE case_id=?1 AND id=?2",
                params![case_id, manifest.set_id],
                |row| row.get(0),
            )?,
        })
    }

    pub fn list(&self, case_id: &str) -> DbResult<Vec<ExternalEvidenceSetSummary>> {
        let mut statement = self.tx.prepare(
            "SELECT id,provider,evidence_kind,state,manifest_blake3,
                    json_array_length(json_extract(manifest_json,'$.members')),created_at
             FROM external_evidence_sets
             WHERE case_id=?1 ORDER BY created_at DESC,id DESC",
        )?;
        let rows = statement.query_map([case_id], |row| {
            let provider: String = row.get(1)?;
            let kind: String = row.get(2)?;
            Ok((
                row.get(0)?,
                provider,
                kind,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?;
        rows.map(|row| {
            let (set_id, provider, kind, state, manifest_blake3, member_count, created_at) = row?;
            let provider = parse_provider(&provider)?;
            let kind = parse_kind(&kind)?;
            Ok(ExternalEvidenceSetSummary {
                case_id: case_id.into(),
                set_id,
                provider,
                kind,
                state,
                manifest_blake3,
                member_count,
                created_at,
            })
        })
        .collect()
    }
}

fn parse_provider(
    value: &str,
) -> rusqlite::Result<domain::external_evidence::ExternalEvidenceProvider> {
    use domain::external_evidence::ExternalEvidenceProvider;
    match value {
        "aws" => Ok(ExternalEvidenceProvider::Aws),
        "azure" => Ok(ExternalEvidenceProvider::Azure),
        "gcp" => Ok(ExternalEvidenceProvider::Gcp),
        "kubernetes" => Ok(ExternalEvidenceProvider::Kubernetes),
        "generic" => Ok(ExternalEvidenceProvider::Generic),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn parse_kind(value: &str) -> rusqlite::Result<domain::external_evidence::ExternalEvidenceKind> {
    use domain::external_evidence::ExternalEvidenceKind;
    match value {
        "cloud_trail" => Ok(ExternalEvidenceKind::CloudTrail),
        "azure_activity" => Ok(ExternalEvidenceKind::AzureActivity),
        "gcp_audit" => Ok(ExternalEvidenceKind::GcpAudit),
        "kubernetes_audit" => Ok(ExternalEvidenceKind::KubernetesAudit),
        "etcd_snapshot" => Ok(ExternalEvidenceKind::EtcdSnapshot),
        "volume_snapshot" => Ok(ExternalEvidenceKind::VolumeSnapshot),
        "object_version" => Ok(ExternalEvidenceKind::ObjectVersion),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}
