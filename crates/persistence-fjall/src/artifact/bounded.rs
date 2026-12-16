use super::{decode, ArtifactPage, ArtifactRecordStore, RECORD_FAMILY};
use crate::{
    encode_key, KeyPart, KeyspaceName, Result, ScanDirection, SourceReadSnapshot, VersionedEnvelope,
};

impl<S: crate::read_capability::SourceRecordRead> ArtifactRecordStore<S> {
    pub fn list_by_source_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ArtifactPage> {
        let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source_id.into())])?;
        let page = snapshot.keyset_bounded(
            KeyspaceName::ArtifactRecords,
            &prefix,
            cursor,
            ScanDirection::Forward,
            limit,
            max_bytes,
        )?;
        let records = page
            .entries
            .into_iter()
            .map(|entry| decode(VersionedEnvelope::decode(&entry.value)?))
            .collect::<Result<Vec<_>>>()?;
        Ok(ArtifactPage {
            records,
            next_cursor: page.next_cursor,
        })
    }
}
