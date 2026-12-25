pub(crate) const RBD_MIN_ORDER: u8 = 12;
pub(crate) const RBD_MAX_ORDER: u8 = 25;
pub(crate) const RBD_MAX_OBJECT_PREFIX_LENGTH: usize = 43;

/// Normalized RBD metadata values needed to construct a head-image layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RbdImageMetadata {
    pub name: String,
    pub id: String,
    pub object_prefix: String,
    pub image_size: u64,
    pub order: u8,
    pub features: u64,
    pub stripe_unit: u64,
    pub stripe_count: u64,
    pub data_pool_id: i64,
}
