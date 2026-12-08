#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CephFsSourceCapability {
    MetadataOnly,
    MetadataBrowseable,
    BoundedPreview,
}

impl CephFsSourceCapability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MetadataOnly => "metadata-only",
            Self::MetadataBrowseable => "metadata-browseable",
            Self::BoundedPreview => "bounded-preview",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "metadata-only" => Some(Self::MetadataOnly),
            "metadata-browseable" => Some(Self::MetadataBrowseable),
            "bounded-preview" => Some(Self::BoundedPreview),
            _ => None,
        }
    }
}
