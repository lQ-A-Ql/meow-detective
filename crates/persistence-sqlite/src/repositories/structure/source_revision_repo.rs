use crate::{DbError, DbResult};
use domain::structure::{AcquisitionId, SourceRevisionContent, SourceRevisionRef};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

mod ancestors;
mod ready;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSourceRevisionParentRow {
    pub derived_source_id: String,
    pub parent_source_id: String,
    pub parent_revision: u64,
    pub parent_name: String,
    pub parent_kind: String,
}

pub struct SourceRevisionRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> SourceRevisionRepo<'a, M> {
    pub fn find_current(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> DbResult<Option<(SourceRevisionRef, SourceRevisionContent)>> {
        match self.current(case_id, source_id) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn bind(
        &self,
        case_id: &str,
        source_id: &str,
        content: &SourceRevisionContent,
        allow_new_revision: bool,
    ) -> DbResult<SourceRevisionRef>
    where
        M: crate::CaseWriteMode,
    {
        content
            .validate()
            .map_err(|error| DbError::System(error.to_string()))?;
        let content = serde_json::to_string(content).map_err(json_error)?;
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate))
            .transpose()?;
        require_case(self.conn, case_id, source_id)?;
        let prior: Option<(u64, String)> = self
            .conn
            .query_row(
                "SELECT revision, content_json FROM source_revisions
             WHERE source_id = ?1 ORDER BY revision DESC LIMIT 1",
                [source_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let revision = match prior {
            Some((revision, known_content)) if known_content == content => revision,
            Some(_) if !allow_new_revision => return Err(DbError::SourceRevisionChanged),
            prior => {
                let revision = prior
                    .map_or(0, |entry| entry.0)
                    .checked_add(1)
                    .filter(|value| *value <= i64::MAX as u64)
                    .ok_or_else(|| DbError::System("source revision overflow".into()))?;
                let topology =
                    crate::repositories::TopologyProjectionRepo::<M>::from_conn(self.conn);
                let scopes = if revision > 1 {
                    topology.affected_scopes(source_id)?
                } else {
                    Vec::new()
                };
                self.conn.execute(
                    "INSERT INTO source_revisions (case_id, source_id, revision, content_json)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![case_id, source_id, revision, content],
                )?;
                domain::structure::revoke_source_revision(case_id, source_id);
                for scope in scopes {
                    topology.snapshot_scope(&scope)?;
                }
                revision
            }
        };
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(SourceRevisionRef {
            case_id: case_id.into(),
            source_id: source_id.into(),
            revision,
        })
    }

    fn read_snapshot<T>(&self, read: impl FnOnce() -> DbResult<T>) -> DbResult<T> {
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let result = read()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(result)
    }

    pub fn require_current(&self, reference: &SourceRevisionRef) -> DbResult<()> {
        self.read_snapshot(|| {
            self.require_current_revision(reference)?;
            ancestors::validate(self, &reference.case_id, &reference.source_id, None, false)
        })
    }

    pub fn current_content(
        &self,
        reference: &SourceRevisionRef,
    ) -> DbResult<SourceRevisionContent> {
        self.read_snapshot(|| {
            let (current, content) = self
                .find_current(&reference.case_id, &reference.source_id)?
                .ok_or(DbError::SourceRevisionChanged)?;
            if current != *reference {
                return Err(DbError::SourceRevisionChanged);
            }
            ancestors::validate(self, &reference.case_id, &reference.source_id, None, false)?;
            Ok(content)
        })
    }

    pub fn dependency_revisions(
        &self,
        reference: &SourceRevisionRef,
    ) -> DbResult<Vec<SourceRevisionRef>> {
        self.read_snapshot(|| ancestors::snapshot(self, reference))
    }

    pub fn acquisition_ids(
        &self,
        references: &[SourceRevisionRef],
    ) -> DbResult<Vec<AcquisitionId>> {
        self.read_snapshot(|| {
            let mut acquisitions = references
                .iter()
                .map(|reference| self.current_content(reference).map(|c| c.acquisition_id))
                .collect::<DbResult<Vec<_>>>()?;
            acquisitions.sort_by(|left, right| left.0.cmp(&right.0));
            acquisitions.dedup();
            Ok(acquisitions)
        })
    }

    fn require_current_revision(&self, reference: &SourceRevisionRef) -> DbResult<()> {
        require_case(self.conn, &reference.case_id, &reference.source_id)?;
        let current: Option<u64> = self.conn.query_row(
            "SELECT MAX(revision) FROM source_revisions WHERE source_id = ?1",
            [&reference.source_id],
            |row| row.get(0),
        )?;
        if current != Some(reference.revision) {
            return Err(DbError::SourceRevisionChanged);
        }
        Ok(())
    }

    pub fn current(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> DbResult<(SourceRevisionRef, SourceRevisionContent)> {
        require_case(self.conn, case_id, source_id)?;
        let (revision, json): (u64, String) = self.conn.query_row(
            "SELECT revision, content_json FROM source_revisions WHERE source_id = ?1 ORDER BY revision DESC LIMIT 1",
            [source_id], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((
            SourceRevisionRef {
                case_id: case_id.into(),
                source_id: source_id.into(),
                revision,
            },
            serde_json::from_str(&json).map_err(json_error)?,
        ))
    }

    pub fn find_revision(
        &self,
        reference: &SourceRevisionRef,
    ) -> DbResult<Option<SourceRevisionContent>> {
        require_case(self.conn, &reference.case_id, &reference.source_id)?;
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT content_json FROM source_revisions WHERE source_id=?1 AND revision=?2",
                params![reference.source_id, reference.revision],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| {
            let content: SourceRevisionContent = serde_json::from_str(&json).map_err(json_error)?;
            content
                .validate()
                .map_err(|error| DbError::System(error.to_string()))?;
            Ok(content)
        })
        .transpose()
    }

    pub fn bind_inputs(
        &self,
        case_id: &str,
        derived_source_id: &str,
        inputs: &[SourceRevisionRef],
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if inputs.is_empty() {
            return Err(DbError::System("structure view inputs are missing".into()));
        }
        if inputs.len() > ancestors::MAX_EDGES {
            return Err(DbError::System(
                "structure dependency graph exceeds validation limits".into(),
            ));
        }
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate))
            .transpose()?;
        require_case(self.conn, case_id, derived_source_id)?;
        let mut expected = inputs.to_vec();
        expected.sort_by(|left, right| left.source_id.cmp(&right.source_id));
        for (index, input) in expected.iter().enumerate() {
            if input.case_id != case_id
                || input.source_id == derived_source_id
                || index > 0 && expected[index - 1].source_id == input.source_id
            {
                return Err(DbError::System(
                    "invalid structure view parent identity".into(),
                ));
            }
        }
        ancestors::validate(self, case_id, derived_source_id, Some(&expected), true)?;
        let prior = self.inputs(case_id, derived_source_id)?;
        if !prior.is_empty() && prior != expected {
            return Err(DbError::System("structure view inputs changed".into()));
        }
        if prior.is_empty() {
            for (ordinal, input) in expected.into_iter().enumerate() {
                self.conn.execute(
                    "INSERT INTO structure_view_inputs(case_id,derived_source_id,input_ordinal,
                     parent_source_id,parent_revision) VALUES (?1,?2,?3,?4,?5)",
                    params![
                        case_id,
                        derived_source_id,
                        ordinal,
                        input.source_id,
                        input.revision
                    ],
                )?;
            }
        }
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    pub fn inputs(
        &self,
        case_id: &str,
        derived_source_id: &str,
    ) -> DbResult<Vec<SourceRevisionRef>> {
        require_case(self.conn, case_id, derived_source_id)?;
        let mut statement = self.conn.prepare(
            "SELECT parent_source_id, parent_revision FROM structure_view_inputs
             WHERE derived_source_id = ?1 ORDER BY input_ordinal",
        )?;
        let inputs = statement
            .query_map([derived_source_id], |row| {
                Ok(SourceRevisionRef {
                    case_id: case_id.into(),
                    source_id: row.get(0)?,
                    revision: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for input in &inputs {
            require_case(self.conn, case_id, &input.source_id)?;
        }
        Ok(inputs)
    }

    pub fn derivation_parents(&self, case_id: &str) -> DbResult<Vec<DataSourceRevisionParentRow>> {
        let mut statement = self.conn.prepare(
            "SELECT input.derived_source_id, input.parent_source_id, input.parent_revision,
                    parent.name, parent.kind
             FROM structure_view_inputs AS input
             JOIN data_sources AS derived ON derived.id = input.derived_source_id
             JOIN data_sources AS parent ON parent.id = input.parent_source_id
             WHERE derived.case_id = ?1
             ORDER BY input.derived_source_id, input.parent_source_id",
        )?;
        let rows = statement.query_map([case_id], |row| {
            Ok(DataSourceRevisionParentRow {
                derived_source_id: row.get(0)?,
                parent_source_id: row.get(1)?,
                parent_revision: row.get(2)?,
                parent_name: row.get(3)?,
                parent_kind: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn require_current_inputs(&self, case_id: &str, derived_source_id: &str) -> DbResult<()> {
        self.read_snapshot(|| {
            require_case(self.conn, case_id, derived_source_id)?;
            ancestors::validate(self, case_id, derived_source_id, None, true)
        })
    }
}

fn require_case(conn: &Connection, case_id: &str, source_id: &str) -> DbResult<()> {
    let belongs: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM data_sources WHERE id = ?1 AND case_id = ?2)",
        params![source_id, case_id],
        |row| row.get(0),
    )?;
    if !belongs {
        return Err(DbError::System(
            "source revision belongs to another case or missing source".into(),
        ));
    }
    Ok(())
}

fn json_error(error: serde_json::Error) -> DbError {
    DbError::System(format!("invalid source revision JSON: {error}"))
}
