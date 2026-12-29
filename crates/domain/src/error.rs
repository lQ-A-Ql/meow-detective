//! Error classification primitives shared across domain and service crates.

mod classification;
pub use classification::{ErrorCategory, ServiceErrorCategory};
