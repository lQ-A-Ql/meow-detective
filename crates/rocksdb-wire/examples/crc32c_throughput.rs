use std::{hint::black_box, time::Instant};

use rocksdb_wire::{crc32c, extend_crc32c};

fn main() {
    let bytes = vec![0x5a; 1024 * 1024];
    let expected = crc32c(&bytes);
    for iteration in 1..=5 {
        let started = Instant::now();
        let mut value = 0;
        for _ in 0..256 {
            value = extend_crc32c(black_box(0), black_box(&bytes));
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
