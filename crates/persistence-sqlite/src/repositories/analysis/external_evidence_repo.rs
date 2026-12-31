use domain::external_evidence::{ExternalEvidenceManifest, ExternalEvidenceSetSummary};
use rusqlite::{params, Row};
use serde::de::{value::StrDeserializer, DeserializeOwned};

use crate::repositories::{AuditAction, AuditRepo};
use crate::{CaseReadAccess, CaseWriteTx, DbError, DbResult};

pub struct ExternalEvidenceRepo;

impl ExternalEvidenceRepo {
    pub fn insert(
        tx: &CaseWriteTx<'_>,
        case_id: &str,
        manifest: &ExternalEvidenceManifest,
    ) -> DbResult<ExternalEvidenceSetSummary> {
        let payload =
            serde_json::to_string(manifest).map_err(|error| DbError::System(error.to_string()))?;
        let context = &manifest.context;
        let state = manifest.registration_state();
        let created_at = tx.transaction().query_row(
            "INSERT INTO external_evidence_sets (
                id,case_id,provider,evidence_kind,collection_mode,tenant,account,
                subscription,project,region,zone,request_id,export_id,collector_id,
                collector_version,acquired_at,observed_from,observed_until,retention_until,
                original_timezone,manifest_blake3,manifest_json,state
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,
                       ?15,?16,?17,?18,?19,?20,?21,?22,?23) RETURNING created_at",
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
            |row| row.get(0),
        )?;
        let mut insert = tx.transaction().prepare(
            "INSERT INTO external_evidence_members (
                case_id,set_id,ordinal,locator,object_version,generation,size_bytes,sha256,blake3
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )?;
        for member in &manifest.members {
            insert.execute(params![
                case_id,
                manifest.set_id,
                member.ordinal,
                member.locator,
                member.object_version,
                member.generation,
                member.size_bytes,
                member.sha256,
                member.blake3,
            ])?;
        }
        AuditRepo::new(tx).log_in_transaction(
            tx,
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
            created_at,
        })
    }

    pub fn list(
        session: &(impl CaseReadAccess + ?Sized),
        case_id: &str,
    ) -> DbResult<Vec<ExternalEvidenceSetSummary>> {
        let mut statement = crate::session::read_conn(session).prepare(
            "SELECT id,provider,evidence_kind,state,manifest_blake3,
                    (SELECT COUNT(*) FROM external_evidence_members m
                     WHERE m.case_id=s.case_id AND m.set_id=s.id),created_at
             FROM external_evidence_sets s
             WHERE case_id=?1 ORDER BY created_at DESC,id DESC",
        )?;
        let rows = statement.query_map([case_id], |row| {
            Ok(ExternalEvidenceSetSummary {
                case_id: case_id.into(),
                set_id: row.get(0)?,
                provider: label(row, 1)?,
                kind: label(row, 2)?,
                state: row.get(3)?,
                manifest_blake3: row.get(4)?,
                member_count: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }
}

fn label<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    let text = row.get::<_, String>(column)?;
    T::deserialize(StrDeserializer::<serde::de::value::Error>::new(&text)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}
