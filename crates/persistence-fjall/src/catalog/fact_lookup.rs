use super::{record_key, CatalogPage, CatalogRecordStore, FileEntryRecord};
use crate::{encode_key, KeyPart, KeyspaceName, Result, ScanDirection, SourceReadSnapshot};

const FORMAT: &str = "catalog.fact-lookup-format";
const NAME: &str = "catalog.fact-name-ci";
const PATH: &str = "catalog.fact-path-ci";

pub(super) fn keys(record: &FileEntryRecord) -> Result<[Vec<u8>; 2]> {
    let path = super::path_lookup::normalized(
        &record.path.replace('\\', "/"),
        record.partition_index.unwrap_or(u32::MAX),
    );
    let mut name = prefix(NAME, &record.data_source_id, &record.name)?;
    let mut path = prefix(PATH, &record.data_source_id, &path)?;
    for key in [&mut name, &mut path] {
        key.push(0);
        key.extend_from_slice(record.id.as_bytes());
    }
    Ok([name, path])
}

pub(super) fn mark(source: &str) -> Result<crate::WriteAction> {
    Ok(crate::WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: encode_key(FORMAT, &[KeyPart::Text(source.into())])?,
        value: vec![1],
    })
}

fn prefix(family: &str, source: &str, value: &str) -> Result<Vec<u8>> {
    if value.contains('\0') {
        return Err(crate::FjallStorageError::CatalogIndexCorrupt);
    }
    let mut key = encode_key(family, &[KeyPart::Text(source.into())])?;
    key.extend_from_slice(value.to_ascii_lowercase().as_bytes());
    Ok(key)
}

impl<S: crate::read_capability::SourceRecordRead> CatalogRecordStore<S> {
    pub fn get(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        record_id: &str,
    ) -> Result<Option<FileEntryRecord>> {
        let key = record_key(source_id, record_id)?;
        self.read_record(snapshot, &key, source_id, record_id)
    }

    pub fn contains(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        record_id: &str,
    ) -> Result<bool> {
        snapshot.contains_key(
            KeyspaceName::CatalogRecords,
            &record_key(source_id, record_id)?,
        )
    }

    pub fn facts_by_name(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        name: &str,
        exact: bool,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<CatalogPage> {
        let mut key = prefix(NAME, source, name)?;
        if exact {
            key.push(0);
        }
        self.fact_page(snapshot, source, &key, cursor, limit)
    }

    pub fn facts_by_path_prefix(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        path: &str,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<CatalogPage> {
        self.fact_page(
            snapshot,
            source,
            &prefix(PATH, source, path)?,
            cursor,
            limit,
        )
    }

    fn fact_page(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        prefix: &[u8],
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<CatalogPage> {
        if snapshot
            .get(
                KeyspaceName::Meta,
                &encode_key(FORMAT, &[KeyPart::Text(source.into())])?,
            )?
            .as_deref()
            != Some(&[1])
        {
            if self.count(snapshot, Some(source))? == 0 {
                return Ok(CatalogPage {
                    records: Vec::new(),
                    next_cursor: None,
                });
            }
            return Err(crate::FjallStorageError::CatalogIndexCorrupt);
        }
        self.page_from_index(snapshot, prefix, cursor, ScanDirection::Forward, limit)
    }
}
