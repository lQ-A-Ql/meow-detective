use super::super::{session::read_conn, StagingReadAccess};
use super::{file, StagingFile};
use persistence_sqlite::DbResult;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StagingTreeShape {
    pub roots: u64,
    pub root_children: u64,
    pub reachable: u64,
    pub orphans: u64,
}

pub fn tree_shape(
    staging: &impl StagingReadAccess,
    source: &str,
    partition: usize,
    root: &str,
) -> DbResult<StagingTreeShape> {
    let connection = read_conn(staging);
    let roots = connection.query_row(
        "SELECT COUNT(*) FROM file_entries
         WHERE data_source_id=?1 AND partition_index=?2 AND parent_id IS NULL",
        params![source, partition as i64],
        |row| row.get(0),
    )?;
    let root_children = connection.query_row(
        "SELECT COUNT(*) FROM file_entries
         WHERE data_source_id=?1 AND partition_index=?2 AND parent_id=?3",
        params![source, partition as i64, root],
        |row| row.get(0),
    )?;
    let reachable = connection.query_row(
        "WITH RECURSIVE reachable(id) AS (
             SELECT id FROM file_entries
              WHERE data_source_id=?1 AND partition_index=?2 AND parent_id IS NULL
             UNION ALL
             SELECT child.id FROM file_entries child
             JOIN reachable parent ON child.parent_id=parent.id
              WHERE child.data_source_id=?1 AND child.partition_index=?2
         ) SELECT COUNT(*) FROM reachable",
        params![source, partition as i64],
        |row| row.get(0),
    )?;
    let orphans = connection.query_row(
        "SELECT COUNT(*) FROM file_entries child
         WHERE child.data_source_id=?1 AND child.partition_index=?2
           AND child.parent_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM file_entries parent WHERE parent.id=child.parent_id
           )",
        params![source, partition as i64],
        |row| row.get(0),
    )?;
    Ok(StagingTreeShape {
        roots,
        root_children,
        reachable,
        orphans,
    })
}

pub fn nonempty_media_target(
    staging: &impl StagingReadAccess,
    source: &str,
    partition: usize,
) -> DbResult<Option<(StagingFile, bool)>> {
    let selected: Option<(String, bool)> = read_conn(staging)
        .query_row(
            "SELECT id, CASE WHEN LOWER(name) GLOB '*.mp4' OR LOWER(name) GLOB '*.mov'
                    OR LOWER(name) GLOB '*.avi' OR LOWER(name) GLOB '*.mkv'
                    OR LOWER(name) GLOB '*.wmv' OR LOWER(name) GLOB '*.webm'
                    OR LOWER(name) GLOB '*.mp3' OR LOWER(name) GLOB '*.wav'
                    OR LOWER(name) GLOB '*.flac' OR LOWER(name) GLOB '*.m4a'
                    THEN 1 ELSE 0 END AS is_media
             FROM file_entries
             WHERE data_source_id=?1 AND partition_index=?2
               AND entry_type='file' AND size>0
             ORDER BY is_media DESC,size DESC LIMIT 1",
            params![source, partition as i64],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    selected
        .map(|(id, media)| file(staging, &id).map(|entry| entry.map(|entry| (entry, media))))
        .transpose()
        .map(Option::flatten)
}
