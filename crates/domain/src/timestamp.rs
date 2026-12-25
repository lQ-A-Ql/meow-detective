//! Unified timestamp validation and conversion utilities.
//!
//! Provides consistent timestamp handling across all parsers and formats.
//! All timestamps should be validated through this module to ensure consistency.

use chrono::{DateTime, Datelike, TimeZone, Utc};

/// Minimum valid year for forensic timestamps (1970 = Unix epoch).
const MIN_YEAR: i32 = 1970;

/// Maximum valid year for forensic timestamps (2100).
const MAX_YEAR: i32 = 2100;

/// Validate a `DateTime<Utc>` timestamp.
///
/// Rejects timestamps outside the range [1970, 2100].
/// Returns `Some(dt)` if valid, `None` if out of range.
///
/// # Example
/// ```
/// use chrono::{Datelike, TimeZone, Utc};
/// use domain::timestamp::validate_timestamp;
///
/// let valid = Utc.timestamp_opt(1609459200, 0).single().unwrap(); // 2021-01-01
/// assert!(validate_timestamp(valid).is_some());
/// ```
pub fn validate_timestamp(dt: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let year = dt.year();
    if (MIN_YEAR..=MAX_YEAR).contains(&year) {
        Some(dt)
    } else {
        None
    }
}

/// Convert a Windows FILETIME to `DateTime<Utc>`.
///
/// FILETIME is a 64-bit value representing the number of 100-nanosecond
/// intervals since January 1, 1601 (UTC).
///
/// Returns `None` if:
/// - The value is 0 (unset)
/// - The high bit is set (invalid)
/// - The conversion fails
///
/// # Example
/// ```
/// use chrono::Datelike;
/// use domain::timestamp::filetime_to_datetime;
///
/// // FILETIME for 2021-01-01 00:00:00 UTC
/// let ft: u64 = 132562608000000000;
/// let dt = filetime_to_datetime(ft).unwrap();
/// assert_eq!(dt.year(), 2021);
/// ```
pub fn filetime_to_datetime(ft: u64) -> Option<DateTime<Utc>> {
    if ft == 0 || ft >= 0x8000000000000000 {
        return None;
    }

    // Convert from 100-nanosecond intervals since 1601-01-01
    // to seconds since 1970-01-01 (Unix epoch)
    // EPOCH_DIFF = 134774 days * 86400 seconds * 10_000_000 (100ns intervals)
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;

    let unix_100ns = ft.checked_sub(EPOCH_DIFF)?;
    let unix_secs = (unix_100ns / 10_000_000) as i64;
    let unix_nanos = ((unix_100ns % 10_000_000) * 100) as u32;

    let dt = Utc.timestamp_opt(unix_secs, unix_nanos).single()?;
    validate_timestamp(dt)
}

/// Convert an NTFS timestamp to `DateTime<Utc>`.
///
/// NTFS timestamps are identical to FILETIME (100-nanosecond intervals
/// since 1601-01-01).
pub fn ntfs_time_to_datetime(ntfs_time: u64) -> Option<DateTime<Utc>> {
    filetime_to_datetime(ntfs_time)
}

/// Convert a Unix timestamp (seconds since 1970-01-01) to `DateTime<Utc>`.
///
/// Returns `None` if the timestamp is out of valid range.
///
/// # Example
/// ```
/// use chrono::Datelike;
/// use domain::timestamp::unix_to_datetime;
///
/// let dt = unix_to_datetime(1609459200).unwrap(); // 2021-01-01 00:00:00
/// assert_eq!(dt.year(), 2021);
/// ```
pub fn unix_to_datetime(secs: i64) -> Option<DateTime<Utc>> {
    let dt = Utc.timestamp_opt(secs, 0).single()?;
    validate_timestamp(dt)
}

#[cfg(test)]
#[path = "../tests/unit/timestamp.rs"]
mod tests;
