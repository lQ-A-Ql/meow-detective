//! Shared image plans and read-only partition discovery.

pub mod e01_plan;
pub mod e01_reader_cache;
pub mod partition_probe;

#[cfg(test)]
#[path = "../tests/unit/reader_resources.rs"]
mod tests;
