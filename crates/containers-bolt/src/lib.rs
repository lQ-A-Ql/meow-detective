//! Read-only Bolt container access through the Go-compatible bbolt implementation.
mod error;
mod model;
mod read;
mod walk;
#[cfg(feature = "worker")]
mod worker;
pub mod worker_wire;

pub use error::BoltError;
pub use model::{
    BoltEntry, BoltMetadata, BoltReadOptions, BoltReadReport, BoltWorkerInput, BoltWorkerLimits,
};
pub use read::{read_bolt, read_bolt_file};
#[cfg(feature = "worker")]
pub use worker::exit_code as worker_exit_code;
pub use worker_wire::read_response::Result as ReadResponseResult;
