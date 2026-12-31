//! Offline OSDMap decoding and placement from rados-rs.

pub mod crush;
pub mod denc;
pub mod osdmap;
pub use denc::*;
pub use osdmap::{OSDMap, PgPool};

mod pool_flags {
    bitflags::bitflags! {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct PoolFlags: u64 {
            const HASHPSPOOL = 1 << 0;
            const FULL = 1 << 1;
            const INCOMPLETE_CLONES = 1 << 3;
            const FULL_QUOTA = 1 << 10;
            const EIO = 1 << 16;
        }
    }
}
