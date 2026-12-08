#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSystemReadCapabilities {
    pub range: FileRangeMode,
    pub seek: FileSeekMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRangeMode {
    Unavailable,
    BoundedRandom,
    DecodePrefix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSeekMode {
    Unavailable,
    Native,
    WholeFileBuffer,
    DecodeReplay,
}
