//! Email evidence extraction (EML/EMLX, mbox, Foxmail `.box`, PST/OST).

mod container;
mod dispatch;
mod eml;
mod foxmail;
mod mbox;
mod pst;
mod shared;

pub(super) use dispatch::extract_email_candidate;

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/email/mod.rs"]
mod tests;
