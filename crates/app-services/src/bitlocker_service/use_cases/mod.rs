//! Application use-case entry points with credential unlocks grouped together.
mod complete_unlock;
mod context;
mod inspect;
mod lock;
mod unlock;

use super::BitLockerServiceError;
pub(super) use complete_unlock::complete_verified_unlock;
pub(super) use context::{UnlockContext, UnlockMethod};
pub use inspect::inspect_bitlocker_volume;
pub use lock::lock_bitlocker_volume;
pub use unlock::{unlock_bitlocker_with_password, unlock_bitlocker_with_recovery_password};
