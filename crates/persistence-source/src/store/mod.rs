//! Semantic source-storage facades hiding raw keyspace/key/envelope mechanics.

pub mod analysis_baseline;
mod durability;
pub mod generation;
pub mod meta;
pub mod meta_records;

pub use durability::WriteDurability;
