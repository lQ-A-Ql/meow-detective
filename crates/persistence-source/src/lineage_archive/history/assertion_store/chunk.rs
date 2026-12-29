use rusqlite::params;

pub(super) const CHUNK_ROWS: usize = 65_536;

pub(super) struct PendingAssertionRow {
    pub(super) logical_key: String,
    pub(super) version_id: String,
    pub(super) ordinal: i64,
    pub(super) case_row_id: i64,
    pub(super) content_sha256: Vec<u8>,
    pub(super) relation: u8,
}

pub(super) fn encode_sha256(value: &str) -> Vec<u8> {
    if value.len() == 64 {
        if let Ok(bytes) = hex::decode(value) {
            return bytes;
        }
    }
    value.as_bytes().to_vec()
}

pub(super) fn decode_sha256(bytes: &[u8]) -> crate::lineage_archive::Result<String> {
    if bytes.len() == 32 {
        Ok(hex::encode(bytes))
    } else {
        std::str::from_utf8(bytes)
            .map(ToOwned::to_owned)
            .map_err(|_| crate::lineage_archive::Error::Conflict("archive history digest"))
    }
}

pub(super) fn flush_chunk(
    tx: &rusqlite::Transaction<'_>,
    seq: i64,
    chunk: &mut Vec<PendingAssertionRow>,
) -> crate::lineage_archive::Result<()> {
    if chunk.is_empty() {
        return Ok(());
    }
    chunk.sort_unstable_by(|a, b| {
        a.logical_key
            .cmp(&b.logical_key)
            .then(a.ordinal.cmp(&b.ordinal))
    });
    {
        let mut insert_head = tx.prepare_cached(
            "INSERT INTO heads(id, seq, ordinal, case_id, version_id, content_sha256, relation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for row in chunk.iter() {
            insert_head.execute(params![
                row.logical_key.as_str(),
                seq,
                row.ordinal,
                row.case_row_id,
                row.version_id.as_str(),
                row.content_sha256.as_slice(),
                row.relation
            ])?;
        }
    }
    chunk.sort_unstable_by(|a, b| {
        a.version_id
            .cmp(&b.version_id)
            .then(a.ordinal.cmp(&b.ordinal))
    });
    {
        let mut insert_version = tx.prepare_cached(
            "INSERT INTO versions(id, seq, ordinal, case_id, logical_key, content_sha256, relation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for row in chunk.iter() {
            insert_version.execute(params![
                row.version_id.as_str(),
                seq,
                row.ordinal,
                row.case_row_id,
                row.logical_key.as_str(),
                row.content_sha256.as_slice(),
                row.relation
            ])?;
        }
    }
    chunk.clear();
    Ok(())
}
