use crate::{DbError, DbResult};
use domain::structure::{
    NativeVersion, ObservationId, ObservationIndex, ObservationLocation, SourceRevisionRef,
};
use rusqlite::{params, Connection};

mod archive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationState {
    Pending,
    Published,
}

impl ObservationState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Published => "published",
        }
    }
}

pub struct StructureObservationRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureObservationRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert(
        &self,
        case_id: &str,
        index: &ObservationIndex,
        state: ObservationState,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        validate_index(case_id, index)?;
        let tx = crate::atomic::AtomicWrite::new(self.conn)?;
        crate::repositories::SourceRevisionRepo::<M>::from_conn(&tx)
            .require_current(&index.source)?;
        self.insert_fact(case_id, index)?;
        tx.execute(
            "INSERT INTO structure_observation_receipts
                (observation_id,attempt_id,generation,receipt,state)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(observation_id,attempt_id) DO UPDATE SET
                generation=excluded.generation,receipt=excluded.receipt,state=excluded.state
             WHERE generation<>excluded.generation OR receipt<>excluded.receipt
                OR (state='pending' AND excluded.state='published')",
            params![
                index.id.0,
                index.attempt_id,
                index.generation,
                index.receipt,
                state.as_str()
            ],
        )?;
        if state == ObservationState::Published {
            tx.execute(
                "UPDATE structure_observations SET state='published'
                 WHERE id=?1 AND case_id=?2 AND state='pending'",
                params![index.id.0, case_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn insert_fact(&self, case_id: &str, index: &ObservationIndex) -> DbResult<()> {
        let (location_kind, byte_offset, byte_length, gap_reason) = location_columns(index);
        let native_version = serde_json::to_string(&index.version)
            .map_err(|error| DbError::System(error.to_string()))?;
        let inserted = self.conn.execute(
            "INSERT INTO structure_observations (
                id, case_id, source_id, source_revision, native_identity,
                native_version_json, location_kind, byte_offset, byte_length,
                gap_reason, parser_version, native_checksum_verified, detail_key,
                detail_blake3
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                       ?13, ?14) ON CONFLICT(id) DO NOTHING",
            params![
                index.id.0,
                case_id,
                index.source.source_id,
                index.source.revision,
                index.native_identity,
                native_version,
                location_kind,
                byte_offset,
                byte_length,
                gap_reason,
                index.parser_version,
                index.native_checksum_verified,
                index.detail_key,
                index.detail_blake3,
            ],
        )?;
        if inserted == 0 {
            let prior = self
                .find(case_id, &index.id)?
                .ok_or_else(|| DbError::System("missing observation binding".into()))?;
            if prior.source != index.source
                || prior.native_identity != index.native_identity
                || prior.version != index.version
                || prior.location != index.location
                || prior.parser_version != index.parser_version
                || prior.native_checksum_verified != index.native_checksum_verified
                || prior.detail_key != index.detail_key
                || prior.detail_blake3 != index.detail_blake3
            {
                return Err(DbError::System("structure observation changed".into()));
            }
        }
        Ok(())
    }

    pub fn find(&self, case_id: &str, id: &ObservationId) -> DbResult<Option<ObservationIndex>> {
        self.query(
            "WHERE observation.id=?1 AND observation.case_id=?2",
            params![id.0, case_id],
        )
        .map(|mut values| values.pop())
    }

    pub fn list_published(&self, source: &SourceRevisionRef) -> DbResult<Vec<ObservationIndex>> {
        self.query(
            "WHERE observation.case_id=?1 AND observation.source_id=?2
               AND observation.source_revision=?3 AND observation.state='published'
             ORDER BY observation.id",
            params![source.case_id, source.source_id, source.revision],
        )
    }

    pub fn count_published(&self, source: &SourceRevisionRef) -> DbResult<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM structure_observations
             WHERE case_id=?1 AND source_id=?2 AND source_revision=?3
               AND state='published'",
            params![source.case_id, source.source_id, source.revision],
            |row| row.get(0),
        )?;
        u64::try_from(count)
            .map_err(|_| DbError::System("structure observation count is invalid".into()))
    }

    fn query(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
    ) -> DbResult<Vec<ObservationIndex>> {
        let sql = format!(
            "SELECT observation.id, observation.case_id, observation.source_id,
                    observation.source_revision, observation.native_identity,
                    observation.native_version_json, observation.location_kind,
                    observation.byte_offset, observation.byte_length,
                    observation.gap_reason, observation.parser_version,
                    observation.native_checksum_verified, observation.detail_key,
                    observation.detail_blake3, binding.attempt_id,
                    binding.generation, binding.receipt
             FROM structure_observations AS observation
             JOIN structure_observation_receipts binding ON binding.sequence=(
                SELECT MAX(sequence) FROM structure_observation_receipts
                WHERE observation_id=observation.id AND state=observation.state
             )
             {filter}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params, parse_index)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

fn validate_index(case_id: &str, index: &ObservationIndex) -> DbResult<()> {
    if index.source.case_id != case_id
        || index.native_identity.is_empty()
        || index.parser_version.is_empty()
        || index.detail_key.is_empty()
        || index.attempt_id.is_empty()
        || index.generation.is_empty()
        || !domain::digest::is_digest_256(&index.detail_blake3)
        || !domain::digest::is_digest_256(&index.receipt)
    {
        return Err(DbError::System(
            "structure observation identity is invalid".into(),
        ));
    }
    if let ObservationLocation::SourceWindow {
        byte_offset,
        byte_length,
    } = index.location
    {
        if byte_length == 0 || byte_offset.checked_add(byte_length).is_none() {
            return Err(DbError::System(
                "structure observation range is invalid".into(),
            ));
        }
    }
    Ok(())
}

fn location_columns(
    index: &ObservationIndex,
) -> (&'static str, Option<i64>, Option<i64>, Option<&str>) {
    match &index.location {
        ObservationLocation::SourceWindow {
            byte_offset,
            byte_length,
        } => (
            "source_window",
            i64::try_from(*byte_offset).ok(),
            i64::try_from(*byte_length).ok(),
            None,
        ),
        ObservationLocation::Unavailable { reason } => {
            ("unavailable", None, None, Some(reason.as_str()))
        }
    }
}

fn parse_index(row: &rusqlite::Row<'_>) -> rusqlite::Result<ObservationIndex> {
    let native_version: String = row.get(5)?;
    let location_kind: String = row.get(6)?;
    let byte_offset: Option<i64> = row.get(7)?;
    let byte_length: Option<i64> = row.get(8)?;
    let gap_reason: Option<String> = row.get(9)?;
    let location = match location_kind.as_str() {
        "source_window" => ObservationLocation::SourceWindow {
            byte_offset: to_u64(byte_offset, 7)?,
            byte_length: to_u64(byte_length, 8)?,
        },
        "unavailable" => ObservationLocation::Unavailable {
            reason: gap_reason.ok_or_else(|| conversion_error(9, "missing location gap"))?,
        },
        _ => return Err(conversion_error(6, "invalid observation location")),
    };
    Ok(ObservationIndex {
        id: ObservationId(row.get(0)?),
        source: SourceRevisionRef {
            case_id: row.get(1)?,
            source_id: row.get(2)?,
            revision: to_u64(Some(row.get::<_, i64>(3)?), 3)?,
        },
        native_identity: row.get(4)?,
        version: serde_json::from_str::<NativeVersion>(&native_version)
            .map_err(|error| conversion_error(5, &format!("invalid native version: {error}")))?,
        location,
        parser_version: row.get(10)?,
        native_checksum_verified: row.get(11)?,
        detail_key: row.get(12)?,
        detail_blake3: row.get(13)?,
        attempt_id: row.get(14)?,
        generation: row.get(15)?,
        receipt: row.get(16)?,
    })
}

fn to_u64(value: impl Into<Option<i64>>, column: usize) -> rusqlite::Result<u64> {
    let value = value
        .into()
        .ok_or_else(|| conversion_error(column, "required integer is missing"))?;
    u64::try_from(value).map_err(|_| conversion_error(column, "integer is out of range"))
}

fn conversion_error(column: usize, message: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            message.to_owned(),
        )),
    )
}
