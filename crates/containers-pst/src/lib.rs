mod header;
mod props;
mod reader;
mod types;

pub mod error;
pub mod foxmail;
pub mod mbox;
pub mod message;
pub mod ost;
pub mod pst;

pub use error::PstError;
pub use types::{
    ContainerMessage, ContainerMessage as MboxMessage, ContainerMessage as PstMessage,
    PstAttachment, PstCalendar, PstContact, PstFolder,
};

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
