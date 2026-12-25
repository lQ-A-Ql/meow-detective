mod projection;
mod read;

pub use io_mbox::format::MboxFormat as MboxVariant;
pub use read::{detect_variant, visit_mbox, MboxRecord, MboxSource};
