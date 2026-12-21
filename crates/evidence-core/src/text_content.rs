/// Bounded content classification shared by indexing and preview callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextContentStatus {
    TextUtf8,
    TextUtf16Le,
    TextUtf16Be,
    Binary,
    UnsupportedEncoding,
}

pub const CONTENT_SNIFF_BYTES: usize = 64 * 1024;

pub fn classify_text_bytes(data: &[u8], mime_hint: Option<&str>) -> TextContentStatus {
    let binary_hint = mime_hint.is_some_and(|mime| {
        !mime.starts_with("text/")
            && mime != "application/json"
            && mime != "application/xml"
            && mime != "application/javascript"
    });
    if binary_hint {
        return TextContentStatus::Binary;
    }
    if data.starts_with(&[0xFF, 0xFE]) {
        return if valid_utf16(data, true) {
            TextContentStatus::TextUtf16Le
        } else {
            TextContentStatus::UnsupportedEncoding
        };
    }
    if data.starts_with(&[0xFE, 0xFF]) {
        return if valid_utf16(data, false) {
            TextContentStatus::TextUtf16Be
        } else {
            TextContentStatus::UnsupportedEncoding
        };
    }
    let sample = &data[..data.len().min(CONTENT_SNIFF_BYTES)];
    if sample.iter().filter(|byte| **byte == 0).count() * 10 > sample.len() {
        return TextContentStatus::Binary;
    }
    let utf8 = std::str::from_utf8(sample);
    if utf8.is_ok() || utf8.is_err_and(|error| error.error_len().is_none()) {
        TextContentStatus::TextUtf8
    } else {
        TextContentStatus::UnsupportedEncoding
    }
}

fn valid_utf16(data: &[u8], little_endian: bool) -> bool {
    let sample_len = data.len().min(CONTENT_SNIFF_BYTES);
    let bytes = &data[2..sample_len - (sample_len.saturating_sub(2) % 2)];
    if !bytes.len().is_multiple_of(2) {
        return false;
    }
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        units.push(if little_endian {
            u16::from_le_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_be_bytes([chunk[0], chunk[1]])
        });
    }
    if units
        .last()
        .is_some_and(|unit| (0xD800..=0xDBFF).contains(unit))
        && sample_len < data.len()
    {
        units.pop();
    }
    String::from_utf16(&units).is_ok()
}
