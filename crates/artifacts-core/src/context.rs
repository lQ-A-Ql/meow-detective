use domain::FileEntryId;
use std::io;

pub struct ArtifactContext<'input> {
    pub file_id: FileEntryId,
    pub file_path: String,
    pub reader: Box<dyn io::Read + 'input>,
}

pub struct ArtifactCompanion {
    pub file_id: FileEntryId,
    pub file_path: String,
    pub data: Vec<u8>,
}
