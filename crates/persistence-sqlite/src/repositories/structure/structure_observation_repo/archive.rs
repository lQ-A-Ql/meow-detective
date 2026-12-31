use domain::structure::{ObservationDetail, ObservationId, ObservationIndex};
use rusqlite::{params, OptionalExtension};

use super::{DbError, DbResult, StructureObservationRepo};

impl<M: crate::CaseAccessMode> StructureObservationRepo<'_, M> {
    pub fn archive_source(
        &self,
        case: &str,
        source: &str,
        mut load: impl FnMut(&ObservationIndex) -> DbResult<ObservationDetail>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let mut cursor = String::new();
        loop {
            let page = self.query(
                "WHERE observation.case_id=?1 AND observation.source_id=?2
                   AND observation.state='published' AND observation.id>?3
                 ORDER BY observation.id LIMIT 128",
                params![case, source, cursor],
            )?;
            if page.is_empty() {
                return Ok(());
            }
            for index in page {
                if self.archived_detail(case, &index.id)?.is_none() {
                    let payload = serde_json::to_vec(&load(&index)?)
                        .map_err(|error| DbError::System(error.to_string()))?;
                    verify(&payload, &index.detail_blake3)?;
                    self.conn.execute(
                        "INSERT INTO archived_observation_details(observation_id,payload)
                         VALUES (?1,?2)",
                        params![index.id.0, payload],
                    )?;
                }
                cursor = index.id.0;
            }
        }
    }

    pub fn archived_detail(
        &self,
        case: &str,
        id: &ObservationId,
    ) -> DbResult<Option<ObservationDetail>> {
        let stored: Option<(Vec<u8>, String)> = self
            .conn
            .query_row(
                "SELECT a.payload,o.detail_blake3 FROM archived_observation_details a
                 JOIN structure_observations o ON o.id=a.observation_id
                 WHERE o.case_id=?1 AND o.id=?2",
                params![case, id.0],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        stored
            .map(|(payload, digest)| {
                verify(&payload, &digest)?;
                serde_json::from_slice(&payload).map_err(|error| DbError::System(error.to_string()))
            })
            .transpose()
    }
}

fn verify(payload: &[u8], digest: &str) -> DbResult<()> {
    if blake3::hash(payload).to_hex().as_str() != digest {
        return Err(DbError::System(
            "archived observation digest mismatch".into(),
        ));
    }
    Ok(())
}
