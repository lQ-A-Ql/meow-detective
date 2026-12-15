use super::*;
use std::io::Cursor;

#[test]
fn detect_utf8() {
    let data = "Hello World".as_bytes();
    let info = TextService::detect_encoding(data);
    assert_eq!(info.name, "UTF-8");
}

#[test]
fn detect_utf8_bom() {
    let data = [0xEF, 0xBB, 0xBF, b'H', b'e', b'l', b'l', b'o'];
    let info = TextService::detect_encoding(&data);
    assert_eq!(info.name, "UTF-8 BOM");
}

#[test]
fn detect_utf16_le() {
    let data = [0xFF, 0xFE, 0x48, 0x00, 0x65, 0x00]; // "He" in UTF-16 LE
    let info = TextService::detect_encoding(&data);
    assert_eq!(info.name, "UTF-16 LE");
}

#[test]
fn detect_gbk() {
    // "你好" in GBK
    let data = [0xC4, 0xE3, 0xBA, 0xC3];
    let info = TextService::detect_encoding(&data);
    assert_eq!(info.name, "GBK");
}

#[test]
fn extract_text_preview_utf8() {
    let data = "Hello\nWorld\nTest".as_bytes();
    let mut cursor = Cursor::new(data);
    let preview = TextService::extract_text_preview(&mut cursor, 1024).unwrap();
    assert_eq!(preview.content, "Hello\nWorld\nTest");
    assert_eq!(preview.encoding, "UTF-8");
    assert_eq!(preview.line_count, 3);
    assert!(!preview.is_binary);
}

#[test]
fn extract_text_preview_binary() {
    let data = [0x00, 0x01, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00];
    let mut cursor = Cursor::new(&data);
    let preview = TextService::extract_text_preview(&mut cursor, 1024).unwrap();
    assert!(preview.is_binary);
}

#[test]
fn detect_utf16_be() {
    let data = [0xFE, 0xFF, 0x00, 0x48, 0x00, 0x65]; // "He" in UTF-16 BE
    let info = TextService::detect_encoding(&data);
    assert_eq!(info.name, "UTF-16 BE");
}

#[test]
fn extract_text_preview_truncated() {
    let data = "Hello World".repeat(1000);
    let mut cursor = Cursor::new(data.as_bytes());
    let preview = TextService::extract_text_preview(&mut cursor, 100).unwrap();
    assert!(preview.is_truncated);
}

#[test]
fn extract_text_preview_empty() {
    let data = b"";
    let mut cursor = Cursor::new(data);
    let preview = TextService::extract_text_preview(&mut cursor, 1024).unwrap();
    assert!(!preview.is_binary);
    assert_eq!(preview.line_count, 0);
}

#[test]
fn decode_text_utf8() {
    let data = "Hello 世界".as_bytes();
    let text = TextService::decode_text(data, UTF_8);
    assert_eq!(text, "Hello 世界");
}
