//! exFAT filesystem reader.
//!
//! Implements the `FileSystemReader` trait for exFAT formatted volumes.
//! Based on the Microsoft exFAT specification.

mod boot;
mod data;
mod dir;
mod fat;
mod filesystem;
mod navigation;
mod reader;
mod time;
mod types;
mod upcase;

pub use reader::ExfatReader;

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
