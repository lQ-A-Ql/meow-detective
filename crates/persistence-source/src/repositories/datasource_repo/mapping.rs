use domain::{
    DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use rusqlite::{types::Type, Row};

pub(super) fn data_source_from_row(row: &Row<'_>) -> rusqlite::Result<DataSource> {
    let warnings = row
        .get::<_, Option<String>>(11)?
        .map(|json| {
            serde_json::from_str(&json).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(11, Type::Text, Box::new(error))
            })
        })
        .transpose()?
        .unwrap_or_default();
    Ok(DataSource {
        id: DataSourceId(row.get(0)?),
        name: row.get(1)?,
        kind: str_to_kind(&row.get::<_, String>(2)?, 2)?,
        source_path: row.get::<_, String>(3)?.into(),
        imported_at: crate::control::sql::parse_datetime(&row.get::<_, String>(4)?, 4)?,
        provenance: DataSourceProvenance {
            source_hash_sha256: row.get(5)?,
            hash_status: match row.get::<_, Option<String>>(6)?.as_deref() {
                None | Some("unknown") => DataSourceHashStatus::Unknown,
                Some("pending") => DataSourceHashStatus::Pending,
                Some("hashed") => DataSourceHashStatus::Hashed,
                Some("failed") => DataSourceHashStatus::Failed,
                Some("unavailable") => DataSourceHashStatus::Unavailable,
                _ => return Err(invalid_text(6, "unknown source hash status")),
            },
            canonical_source_path: row.get::<_, Option<String>>(7)?.map(Into::into),
            evidence_size: row.get(8)?,
            reader_kind: row.get(9)?,
            provenance_status: match row.get::<_, Option<String>>(10)?.as_deref() {
                None | Some("unknown") => DataSourceProvenanceStatus::Unknown,
                Some("recorded") => DataSourceProvenanceStatus::Recorded,
                Some("partial") => DataSourceProvenanceStatus::Partial,
                Some("failed") => DataSourceProvenanceStatus::Failed,
                _ => return Err(invalid_text(10, "unknown source provenance status")),
            },
            warnings,
        },
    })
}

pub(super) fn str_to_kind(value: &str, column: usize) -> rusqlite::Result<DataSourceKind> {
    Ok(match value {
        "raw" => DataSourceKind::Raw,
        "e01" => DataSourceKind::E01,
        "local_disk" => DataSourceKind::LocalDisk,
        "logical_directory" => DataSourceKind::LogicalDirectory,
        "logical_archive" => DataSourceKind::LogicalArchive,
        "android_sparse" => DataSourceKind::AndroidSparse,
        "ceph_rbd" => DataSourceKind::CephRbd,
        "ceph_fs" => DataSourceKind::CephFs,
        "md_raid" => DataSourceKind::MdRaid,
        "lvm_logical_volume" => DataSourceKind::LvmLogicalVolume,
        "btrfs_pool" => DataSourceKind::BtrfsPool,
        "nested_range" => DataSourceKind::NestedRange,
        _ => return Err(invalid_text(column, "unknown source kind")),
    })
}

fn invalid_text(column: usize, message: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        Type::Text,
        std::io::Error::new(std::io::ErrorKind::InvalidData, message).into(),
    )
}
