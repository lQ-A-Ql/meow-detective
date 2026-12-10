use std::{hint::black_box, time::Instant};

use ceph_wire::crc32c::{ceph_crc32c, crc32c, CEPH_CRC32C_INITIAL};

fn main() {
    let bytes = vec![0x5a; 1024 * 1024];
    let expected = ceph_crc32c(&bytes);
    for iteration in 1..=5 {
        let started = Instant::now();
        let mut value = CEPH_CRC32C_INITIAL;
        for _ in 0..256 {
            value = crc32c(black_box(CEPH_CRC32C_INITIAL), black_box(&bytes));
            black_box(value);
        }
        let elapsed = started.elapsed();
        assert_eq!(value, expected);
        println!(
            "iteration={iteration},bytes={},elapsed_ns={},mib_per_second={:.3},crc={value:08x}",
            bytes.len() * 256,
            elapsed.as_nanos(),
            256.0 / elapsed.as_secs_f64(),
        );
    }
}
