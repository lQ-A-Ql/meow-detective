use super::*;

#[test]
fn digest_tracks_only_bytes_accepted_by_the_output() {
    let mut buffer = [0; 3];
    let output = std::io::Cursor::new(buffer.as_mut_slice());
    let mut writer = DigestWriter::new(output);
    assert_eq!(writer.write(b"abcdef").unwrap(), 3);
    assert_eq!(writer.write(b"remaining").unwrap(), 0);
    writer.flush().unwrap();
    let (size, digest) = writer.finish();
    assert_eq!(size, 3);
    assert_eq!(digest, infrastructure::hashing::sha256_bytes(b"abc"));
    assert_eq!(&buffer, b"abc");
}
