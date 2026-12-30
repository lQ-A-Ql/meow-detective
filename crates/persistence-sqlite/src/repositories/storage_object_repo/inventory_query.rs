use domain::structure::{StorageInventory, StorageObjectPage, StorageObjectRow};

use super::{params, DbError, DbResult, StorageObjectRepo};

const PAGE_SIZE: usize = 64;

impl<M: crate::CaseAccessMode> StorageObjectRepo<'_, M> {
    pub fn proposal(
        &self,
        case: &str,
        id: &str,
    ) -> DbResult<Option<domain::structure::StorageProposal>> {
        use rusqlite::OptionalExtension;
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT proposal_json FROM storage_inventory
             WHERE case_id=?1 AND version_id=?2 AND state='planned'",
                params![case, id],
                |row| row.get(0),
            )
            .optional()?;
        json.map(|json| {
            let proposal: domain::structure::StorageProposal =
                serde_json::from_str(&json).map_err(|error| DbError::System(error.to_string()))?;
            if proposal.id().map_err(|e| DbError::System(e.to_string()))? != id {
                return Err(DbError::SourceRevisionChanged);
            }
            Ok(proposal)
        })
        .transpose()
    }

    pub fn list_storage_objects(
        &self,
        case: &str,
        before: Option<u64>,
        history: bool,
    ) -> DbResult<StorageObjectPage> {
        let mut statement = self.conn.prepare(
            "WITH RECURSIVE invalid(source_id) AS (
                 SELECT i.derived_source_id FROM structure_view_inputs i
                 WHERE i.case_id=?1 AND NOT EXISTS(
                     SELECT 1 FROM data_sources s JOIN source_revisions r ON r.source_id=s.id
                     WHERE s.case_id=?1 AND s.id=i.parent_source_id
                     GROUP BY s.id HAVING MAX(r.revision)=i.parent_revision
                 )
                 UNION
                 SELECT i.derived_source_id FROM structure_view_inputs i
                 JOIN invalid ON invalid.source_id=i.parent_source_id WHERE i.case_id=?1
             ), entries AS (
                 SELECT i.*,
                   CASE WHEN i.published_version IS NOT NULL AND NOT EXISTS(
                       SELECT 1 FROM storage_version_publications p WHERE p.version_id=i.published_version
                   ) THEN 'retired'
                   WHEN EXISTS(
                       SELECT 1 FROM storage_inventory_members m
                       JOIN storage_member_facts f ON f.id=m.member_id
                       WHERE m.inventory_id=i.sequence AND (f.source_id IN invalid OR NOT EXISTS(
                           SELECT 1 FROM data_sources s JOIN source_revisions r ON s.id=r.source_id
                           WHERE s.id=f.source_id AND s.case_id=i.case_id
                           GROUP BY s.id HAVING MAX(r.revision)=f.revision
                       ))
                   ) THEN 'invalidated'
                   WHEN EXISTS(
                       SELECT 1 FROM storage_mapping_conflicts WHERE id=i.published_version
                   ) THEN 'conflict'
                   ELSE i.state END AS effective
                 FROM storage_inventory i WHERE i.case_id=?1
             ), classified AS (
               SELECT sequence,object_id,version_id,name,effective,missing_devices,
               effective NOT IN ('retired','invalidated') AND (
                 effective IN ('published','conflict') OR NOT EXISTS(
                    SELECT 1 FROM entries other WHERE other.object_id=i.object_id
                    AND other.sequence<>i.sequence
                    AND (other.effective='published'
                         OR (i.effective IN ('missing','candidate') AND other.effective='planned')
                         OR (i.effective='missing' AND other.effective='candidate')
                         OR (i.effective='missing' AND other.effective='missing' AND EXISTS (
                             SELECT member_id FROM storage_inventory_members WHERE inventory_id=other.sequence
                             EXCEPT SELECT member_id FROM storage_inventory_members WHERE inventory_id=i.sequence
                         )))
                    AND NOT EXISTS (
                        SELECT member_id FROM storage_inventory_members WHERE inventory_id=i.sequence
                        EXCEPT SELECT member_id FROM storage_inventory_members WHERE inventory_id=other.sequence
                    )
                 )
               ) AS is_current FROM entries i
             ), counted AS (
               SELECT *, COUNT(*) FILTER (WHERE NOT is_current)
                 OVER (PARTITION BY object_id) AS history_count FROM classified
             )
             SELECT sequence,object_id,version_id,name,effective,is_current,history_count,missing_devices
             FROM counted WHERE (?2 IS NULL OR sequence<?2) AND (?3 OR is_current)
             ORDER BY sequence DESC LIMIT ?4",
        )?;
        let mut rows = statement.query(params![case, before, history, PAGE_SIZE + 1])?;
        let mut objects = Vec::new();
        let mut next_sequence = None;
        while let Some(row) = rows.next()? {
            if objects.len() == PAGE_SIZE {
                next_sequence = objects.last().map(|row: &StorageObjectRow| row.sequence);
                break;
            }
            let sequence = row.get(0)?;
            let version_id: String = row.get(2)?;
            let state: String = row.get(4)?;
            let publication_sources = if state == "published" {
                self.conn
                    .prepare_cached(
                        "SELECT source_id FROM storage_version_publications WHERE version_id=?1 ORDER BY source_id",
                    )?
                    .query_map([&version_id], |row| row.get(0))?
                    .collect::<Result<Vec<String>, _>>()?
            } else {
                Vec::new()
            };
            let evidence_ids = self
                .conn
                .prepare_cached(
                    "SELECT receipt_id FROM storage_inventory_evidence WHERE inventory_id=?1 ORDER BY receipt_id",
                )?
                .query_map([sequence], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            objects.push(StorageObjectRow {
                sequence,
                current: row.get(5)?,
                history_count: row.get(6)?,
                object_id: row.get(1)?,
                version_id,
                name: row.get(3)?,
                state,
                inventory: self.inventory(sequence, row.get(7)?)?,
                publication_sources,
                evidence_ids,
            });
        }
        Ok(StorageObjectPage {
            objects,
            next_sequence,
        })
    }

    fn inventory(&self, sequence: u64, missing: String) -> DbResult<StorageInventory> {
        let mut statement = self.conn.prepare_cached(
            "SELECT f.kind,f.native_id,f.member_json FROM storage_inventory_members m
             JOIN storage_member_facts f ON f.id=m.member_id
             WHERE m.inventory_id=?1 ORDER BY m.ordinal",
        )?;
        let mut rows = statement.query([sequence])?;
        let mut inventory = None;
        while let Some(row) = rows.next()? {
            let record = inventory.get_or_insert(StorageInventory {
                missing_devices: Default::default(),
                kind: row.get(0)?,
                native_id: row.get(1)?,
                members: Vec::new(),
            });
            record.members.push(
                serde_json::from_str(&row.get::<_, String>(2)?)
                    .map_err(|error| DbError::System(error.to_string()))?,
            );
        }
        let mut inventory =
            inventory.ok_or_else(|| DbError::System("storage inventory is empty".into()))?;
        inventory.missing_devices =
            serde_json::from_str(&missing).map_err(|error| DbError::System(error.to_string()))?;
        Ok(inventory)
    }
}
