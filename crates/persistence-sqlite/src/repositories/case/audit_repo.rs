//! 审计日志仓储。
//!
//! 记录和查询用户或系统在案件中的关键操作，用于安全边界复核、
//! MCP 调用留痕、导出留痕与问题追溯。

use crate::connection::DbResult;
use crate::repositories::ledger_repo::{append_in_transaction_raw, LedgerEntry, LedgerEventInput};
use crate::sql_builder::ClauseBuilder;
use rusqlite::{params, Connection};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AuditLogEntry {
    pub id: String,
    pub case_id: Option<String>,
    pub user_id: String,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub details: String,
    pub ip_address: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy)]
pub enum AuditAction {
    DigestCalculate,
    CaseCreate,
    CaseOpen,
    CaseClose,
    CaseDelete,
    DataSourceImport,
    DataSourceDelete,
    DataSourceRename,
    BitLockerUnlock,
    BitLockerPasswordDictionary,
    BitLockerLock,
    BitLockerKeyRestore,
    BitLockerKeyForget,
    BitLockerCatalogImport,
    FileView,
    FileExtract,
    ImageMount,
    ImageUnmount,
    EmulationPrepare,
    EmulationLaunch,
    EmulationRelease,
    EmulationBypass,
    EmulationOsdataCleanup,
    EmulationLinuxBypass,
    EmulationEfiFallback,
    EmulationFsRepair,
    SearchExecute,
    ReportGenerate,
    ReportExport,
    ArtifactView,
    TimelineView,
    McpToolCall,
    PluginLoad,
    PluginReject,
    PluginExtractFailed,
    LineageAssertionPublish,
    LineageAssertionHead,
    LineageArchivePublish,
    LineageExecutionRecord,
    TopologyJudgment,
    ExternalEvidenceRegister,
}

impl AuditAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DigestCalculate => "evidence.digest",
            Self::CaseCreate => "case.create",
            Self::CaseOpen => "case.open",
            Self::CaseClose => "case.close",
            Self::CaseDelete => "case.delete",
            Self::DataSourceImport => "datasource.import",
            Self::DataSourceDelete => "datasource.delete",
            Self::DataSourceRename => "datasource.rename",
            Self::BitLockerUnlock => "bitlocker.unlock",
            Self::BitLockerPasswordDictionary => "bitlocker.password_dictionary",
            Self::BitLockerLock => "bitlocker.lock",
            Self::BitLockerKeyRestore => "bitlocker.key.restore",
            Self::BitLockerKeyForget => "bitlocker.key.forget",
            Self::BitLockerCatalogImport => "bitlocker.catalog.import",
            Self::FileView => "file.view",
            Self::FileExtract => "file.extract",
            Self::ImageMount => "image.mount",
            Self::ImageUnmount => "image.unmount",
            Self::EmulationPrepare => "emulation.prepare",
            Self::EmulationLaunch => "emulation.launch",
            Self::EmulationRelease => "emulation.release",
            Self::EmulationBypass => "emulation.bypass",
            Self::EmulationOsdataCleanup => "emulation.osdata_cleanup",
            Self::EmulationLinuxBypass => "emulation.linux_bypass",
            Self::EmulationEfiFallback => "emulation.efi_fallback",
            Self::EmulationFsRepair => "emulation.fs_repair",
            Self::SearchExecute => "search.execute",
            Self::ReportGenerate => "report.generate",
            Self::ReportExport => "report.export",
            Self::ArtifactView => "artifact.view",
            Self::TimelineView => "timeline.view",
            Self::McpToolCall => "mcp.tool.call",
            Self::PluginLoad => "plugin.load",
            Self::PluginReject => "plugin.reject",
            Self::PluginExtractFailed => "plugin.extract_failed",
            Self::LineageAssertionPublish => "lineage.assertion.publish",
            Self::LineageAssertionHead => "lineage.assertion.head",
            Self::LineageArchivePublish => "lineage.archive.publish",
            Self::LineageExecutionRecord => "lineage.execution.record",
            Self::TopologyJudgment => "topology.judgment",
            Self::ExternalEvidenceRegister => "external_evidence.register",
        }
    }

    pub fn resource_type(&self) -> &'static str {
        match self {
            Self::DigestCalculate => "evidence",
            Self::CaseCreate | Self::CaseOpen | Self::CaseClose | Self::CaseDelete => "case",
            Self::DataSourceImport | Self::DataSourceDelete | Self::DataSourceRename => {
                "datasource"
            }
            Self::BitLockerUnlock
            | Self::BitLockerPasswordDictionary
            | Self::BitLockerLock
            | Self::BitLockerKeyRestore
            | Self::BitLockerKeyForget
            | Self::BitLockerCatalogImport => "bitlocker",
            Self::FileView | Self::FileExtract => "file",
            Self::ImageMount | Self::ImageUnmount => "mount",
            Self::EmulationPrepare
            | Self::EmulationLaunch
            | Self::EmulationRelease
            | Self::EmulationBypass
            | Self::EmulationOsdataCleanup
            | Self::EmulationLinuxBypass
            | Self::EmulationEfiFallback
            | Self::EmulationFsRepair => "emulation",
            Self::SearchExecute => "search",
            Self::ReportGenerate | Self::ReportExport => "report",
            Self::ArtifactView => "artifact",
            Self::TimelineView => "timeline",
            Self::McpToolCall => "mcp",
            Self::PluginLoad | Self::PluginReject | Self::PluginExtractFailed => "plugin",
            Self::LineageAssertionPublish
            | Self::LineageAssertionHead
            | Self::LineageArchivePublish
            | Self::LineageExecutionRecord => "evidence_lineage",
            Self::TopologyJudgment => "topology",
            Self::ExternalEvidenceRegister => "external_evidence",
        }
    }
}

pub struct AuditRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> AuditRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    /// Case admission requires both sides of every audited write.
    pub fn has_required_tables(&self) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) = 2 FROM main.sqlite_schema
             WHERE type = 'table' AND name IN ('audit_log', 'forensic_ledger')",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn log(
        &self,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let owned_tx = self
            .conn
            .is_autocommit()
            .then(|| {
                rusqlite::Transaction::new_unchecked(
                    self.conn,
                    rusqlite::TransactionBehavior::Immediate,
                )
            })
            .transpose()?;
        self.log_in_transaction_raw(self.conn, case_id, user_id, action, resource_id, details)?;
        if let Some(tx) = owned_tx {
            tx.commit()?;
        }
        Ok(())
    }

    /// Write an audit event using an already-open transaction.
    ///
    /// Callers that are composing the audit write with other repository
    /// mutations must use this entry point so SQLite does not receive a
    /// nested `BEGIN`.
    pub fn log_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.log_in_transaction_raw(
            tx.transaction(),
            case_id,
            user_id,
            action,
            resource_id,
            details,
        )
    }

    pub(crate) fn log_in_transaction_raw(
        &self,
        tx: &Connection,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.log_with_ledger_in_transaction_raw(tx, case_id, user_id, action, resource_id, details)
            .map(|_| ())
    }

    /// Requires the forensic ledger and returns its native entry.
    /// A caller composing publication writes must abort its transaction on error.
    pub fn log_with_ledger_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<LedgerEntry>
    where
        M: crate::CaseWriteMode,
    {
        self.log_with_ledger_in_transaction_raw(
            tx.transaction(),
            case_id,
            user_id,
            action,
            resource_id,
            details,
        )
    }

    pub(crate) fn log_with_ledger_in_transaction_raw(
        &self,
        tx: &Connection,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<LedgerEntry>
    where
        M: crate::CaseWriteMode,
    {
        let scope = crate::atomic::AtomicWrite::new(tx)?;
        let id = self.insert_log(&scope, case_id, user_id, action, resource_id, details)?;
        let entry = append_in_transaction_raw(
            &scope,
            LedgerEventInput {
                case_id,
                audit_id: &id,
                actor_id: user_id,
                action: action.as_str(),
                resource_type: action.resource_type(),
                resource_id,
                details,
            },
        )?;
        scope.commit()?;
        Ok(entry)
    }

    fn insert_log(
        &self,
        tx: &Connection,
        case_id: Option<&str>,
        user_id: &str,
        action: &AuditAction,
        resource_id: Option<&str>,
        details: &str,
    ) -> DbResult<String>
    where
        M: crate::CaseWriteMode,
    {
        let id = Uuid::new_v4().to_string();
        tx.prepare_cached(
            "INSERT INTO audit_log (id, case_id, user_id, action, resource_type, resource_id, details)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?.execute(
            params![
                id,
                case_id,
                user_id,
                action.as_str(),
                action.resource_type(),
                resource_id,
                details,
            ],
        )?;
        Ok(id)
    }

    pub fn log_simple(
        &self,
        case_id: Option<&str>,
        action: &AuditAction,
        resource_id: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.log(case_id, "system", action, resource_id, "{}")
    }

    pub fn query(
        &self,
        case_id: Option<&str>,
        action: Option<&str>,
        limit: u32,
        offset: u64,
    ) -> DbResult<Vec<AuditLogEntry>> {
        let mut builder = ClauseBuilder::new();
        if let Some(cid) = case_id {
            builder.push_eq("case_id", cid.to_string());
        }
        if let Some(act) = action {
            builder.push_eq("action", act.to_string());
        }
        let limit_param = builder.push_param(limit);
        let offset_param = builder.push_param(offset);

        let sql = format!(
            "SELECT id, case_id, user_id, action, resource_type, resource_id, details, ip_address, created_at
             FROM audit_log {}
             ORDER BY created_at DESC LIMIT ?{limit_param} OFFSET ?{offset_param}",
            builder.where_clause(),
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(builder.param_refs().as_slice(), |row| {
            Ok(AuditLogEntry {
                id: row.get(0)?,
                case_id: row.get(1)?,
                user_id: row.get(2)?,
                action: row.get(3)?,
                resource_type: row.get(4)?,
                resource_id: row.get(5)?,
                details: row.get(6)?,
                ip_address: row.get(7)?,
                created_at: row.get(8)?,
            })
        })?;

        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    pub fn count(&self, case_id: Option<&str>) -> DbResult<u64> {
        let (sql, param_values) = match case_id {
            Some(cid) => (
                "SELECT COUNT(*) FROM audit_log WHERE case_id = ?1".to_string(),
                vec![Box::new(cid.to_string()) as Box<dyn rusqlite::types::ToSql>],
            ),
            None => ("SELECT COUNT(*) FROM audit_log".to_string(), vec![]),
        };

        let mut stmt = self.conn.prepare(&sql)?;
        let params_refs: Vec<&dyn rusqlite::types::ToSql> =
            param_values.iter().map(|p| p.as_ref()).collect();
        let count: i64 = stmt.query_row(params_refs.as_slice(), |r| r.get(0))?;
        Ok(count as u64)
    }

    pub fn count_by_action(&self, action: &str) -> DbResult<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = ?1",
            params![action],
            |r| r.get(0),
        )?;
        Ok(count as u64)
    }

    /// Delete audit log entries older than `days` days.
    /// Enforces a minimum retention of 365 days for forensic compliance.
    pub fn cleanup_old(&self, days: u32) -> DbResult<usize>
    where
        M: crate::CaseWriteMode,
    {
        let effective_days = days.max(365);
        tracing::info!(
            requested_days = days,
            effective_days,
            "audit_log cleanup_old"
        );
        let count = self.conn.execute(
            "DELETE FROM audit_log WHERE created_at < datetime('now', ?1)",
            params![format!("-{} days", effective_days)],
        )?;
        Ok(count)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/audit_repo.rs"]
mod tests;
