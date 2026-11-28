use serde::Serialize;

use super::{canonical_identity, CanonicalIdentityError};

pub fn canonical_identity_digest<T: Serialize + ?Sized>(
    domain: &str,
    value: &T,
) -> Result<String, CanonicalIdentityError> {
    let identity = canonical_identity(domain, value)?;
    Ok(identity[domain.len() + 1..].to_owned())
}
