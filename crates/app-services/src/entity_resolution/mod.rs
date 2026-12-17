//! Single-case entity canonicalization and relationship inference.

mod error;
mod merge;
mod relationships;

pub use error::EntityResolutionError;
pub use merge::{EntityMergeEngine, ResolvedEntity};
pub use relationships::{EntityRelationship, EntityRelationshipEngine, RelationshipType};
