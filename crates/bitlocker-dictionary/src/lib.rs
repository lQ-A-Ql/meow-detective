#![cfg_attr(not(test), deny(clippy::unwrap_used))]

mod backend;
mod gpu;
mod parallel;

pub use backend::{DictionaryBackend, DictionaryBackendError};
pub use gpu::GpuError;
pub use parallel::{worker_count, BatchResult};
