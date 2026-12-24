use serde::Serialize;

use super::{canonical_identity::canonical_sha256, CanonicalIdentityError};

pub fn canonical_identity_digest<T: Serialize + ?Sized>(
    domain: &str,
    value: &T,
) -> Result<String, CanonicalIdentityError> {
    canonical_sha256(domain, value)
}
