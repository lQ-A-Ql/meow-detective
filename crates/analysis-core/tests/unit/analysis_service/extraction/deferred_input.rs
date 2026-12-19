use super::*;

#[test]
fn captured_companion_replaces_catalog_size_with_actual_vec_capacity() {
    let mut bytes = Vec::with_capacity(2 * 1024 * 1024);
    bytes.push(b'#');
    let mut extra = 0;
    let open = capture_bytes(bytes, 1, &mut extra);
    assert_eq!(1 + extra, 2 * 1024 * 1024);
    let CandidateSource::Bytes(bytes) = open().unwrap() else {
        panic!("captured byte source");
    };
    assert_eq!(bytes.capacity(), 2 * 1024 * 1024);
    assert_eq!(bytes, [b'#']);
}

#[test]
fn captured_companion_does_not_double_charge_existing_estimate() {
    let bytes = Vec::with_capacity(4096);
    let mut extra = 0;
    let _open = capture_bytes(bytes, 4096, &mut extra);
    assert_eq!(extra, 0);
}
