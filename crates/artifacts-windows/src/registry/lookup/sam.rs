mod aliases;
mod extraction;
mod records;
mod sid;
mod users;

pub use extraction::extract_sam_fields;

#[cfg(test)]
#[path = "../../../tests/unit/registry/sam.rs"]
mod tests;
