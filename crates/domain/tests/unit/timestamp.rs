use super::*;

#[test]
fn validate_timestamp_valid() {
    let dt = Utc.timestamp_opt(1609459200, 0).single().unwrap(); // 2021-01-01
    assert!(validate_timestamp(dt).is_some());
}

#[test]
fn validate_timestamp_too_old() {
    let dt = Utc.timestamp_opt(-1, 0).single().unwrap(); // 1969
    assert!(validate_timestamp(dt).is_none());
}

#[test]
fn validate_timestamp_too_far_future() {
    // 2101-01-01 00:00:00 UTC - should be rejected
    let dt = Utc.timestamp_opt(4133980800, 0).single().unwrap();
    assert!(validate_timestamp(dt).is_none());
}

#[test]
fn filetime_to_datetime_valid() {
    // FILETIME for 2021-01-01 00:00:00 UTC
    // Unix timestamp 1609459200 * 10_000_000 + EPOCH_DIFF
    let ft: u64 = 132_539_328_000_000_000;
    let dt = filetime_to_datetime(ft);
    assert!(dt.is_some(), "FILETIME {} should convert successfully", ft);
    let dt = dt.unwrap();
    assert_eq!(dt.year(), 2021);
    assert_eq!(dt.month(), 1);
    assert_eq!(dt.day(), 1);
}

#[test]
fn filetime_to_datetime_zero() {
    assert!(filetime_to_datetime(0).is_none());
}

#[test]
fn filetime_to_datetime_high_bit_set() {
    assert!(filetime_to_datetime(0x8000000000000000).is_none());
}

#[test]
fn ntfs_time_to_datetime_valid() {
    // NTFS time (same as FILETIME) for 2021-01-01 00:00:00 UTC
    let ntfs_time: u64 = 132_539_328_000_000_000;
    let dt = ntfs_time_to_datetime(ntfs_time);
    assert!(
        dt.is_some(),
        "NTFS time {} should convert successfully",
        ntfs_time
    );
    let dt = dt.unwrap();
    assert_eq!(dt.year(), 2021);
}

#[test]
fn ntfs_time_to_datetime_zero() {
    assert!(ntfs_time_to_datetime(0).is_none());
}

#[test]
fn filetime_to_datetime_pre_unix_epoch_returns_none() {
    assert!(filetime_to_datetime(116_444_735_999_999_999).is_none());
}

#[test]
fn filetime_to_datetime_after_max_year_returns_none() {
    // 2101-01-01 00:00:00 UTC in FILETIME (4133980800 * 10_000_000 + EPOCH_DIFF)
    assert!(filetime_to_datetime(157_784_544_000_000_000).is_none());
}

#[test]
fn filetime_to_datetime_preserves_100ns_precision() {
    let ft: u64 = 132_539_328_000_123_456;
    let dt = filetime_to_datetime(ft).unwrap();
    assert_eq!(dt.timestamp(), 1_609_459_200);
    assert_eq!(dt.timestamp_subsec_nanos(), 12_345_600);
}

#[test]
fn unix_to_datetime_valid() {
    let dt = unix_to_datetime(1609459200).unwrap(); // 2021-01-01
    assert_eq!(dt.year(), 2021);
}
