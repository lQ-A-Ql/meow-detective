use std::sync::LazyLock;

use super::{LeafCache, LeafCacheLimits};

pub fn global_leaf_cache() -> &'static LeafCache {
    static CACHE: LazyLock<LeafCache> = LazyLock::new(|| {
        LeafCache::new(LeafCacheLimits {
            max_bytes: 64 * crate::resource_budget::MIB,
            max_entries: 4096,
        })
        .expect("fixed global leaf-cache limits must be valid")
    });
    &CACHE
}
