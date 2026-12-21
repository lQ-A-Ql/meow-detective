use std::io::Read;

#[derive(Debug, Clone)]
pub struct ExtractedText {
    pub file_id: String,
    pub content: String,
    pub encoding: String,
    pub extractable: bool,
    pub byte_count: u64,
}

pub use evidence_core::{classify_text_bytes, TextContentStatus, CONTENT_SNIFF_BYTES};

const MAX_TEXT_BYTES: u64 = 10 * 1024 * 1024;

pub fn extract_text(reader: impl Read, file_id: &str, mime_hint: Option<&str>) -> ExtractedText {
    let mut buf = Vec::new();
    match reader.take(MAX_TEXT_BYTES).read_to_end(&mut buf) {
        Ok(_) => {}
        Err(_) => {
            return ExtractedText {
                file_id: file_id.to_string(),
                content: String::new(),
                encoding: "error".to_string(),
                extractable: false,
                byte_count: 0,
            };
        }
    }

    extract_text_bytes(buf, file_id, mime_hint)
}

pub fn extract_text_bytes(
    mut buf: Vec<u8>,
    file_id: &str,
    mime_hint: Option<&str>,
) -> ExtractedText {
    buf.truncate(MAX_TEXT_BYTES as usize);
    let byte_count = buf.len() as u64;
    let status = classify_text_bytes(&buf, mime_hint);
    if matches!(
        status,
        TextContentStatus::Binary | TextContentStatus::UnsupportedEncoding
    ) {
        return ExtractedText {
            file_id: file_id.to_string(),
            content: String::new(),
            encoding: if status == TextContentStatus::Binary {
                "binary".to_string()
            } else {
                "unsupported_encoding".to_string()
            },
            extractable: false,
            byte_count,
        };
    }
    if buf.len() >= 2 {
        if status == TextContentStatus::TextUtf16Le {
            return extract_utf16_le(file_id, &buf, byte_count);
        }
        if status == TextContentStatus::TextUtf16Be {
            return extract_utf16_be(file_id, &buf, byte_count);
        }
    }

    let Ok(content) = String::from_utf8(buf) else {
        return invalid_encoding(file_id, byte_count);
    };

    ExtractedText {
        file_id: file_id.to_string(),
        content,
        encoding: "utf-8".to_string(),
        extractable: true,
        byte_count,
    }
}

fn extract_utf16_le(file_id: &str, buf: &[u8], byte_count: u64) -> ExtractedText {
    if buf.len() < 2 || !(buf.len() - 2).is_multiple_of(2) {
        return invalid_encoding(file_id, byte_count);
    }
    let chars: Vec<u16> = buf[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let Ok(content) = String::from_utf16(&chars) else {
        return invalid_encoding(file_id, byte_count);
    };
    let extractable = true;
    ExtractedText {
        file_id: file_id.to_string(),
        content,
        encoding: "utf-16le".to_string(),
        extractable,
        byte_count,
    }
}

fn extract_utf16_be(file_id: &str, buf: &[u8], byte_count: u64) -> ExtractedText {
    if buf.len() < 2 || !(buf.len() - 2).is_multiple_of(2) {
        return invalid_encoding(file_id, byte_count);
    }
    let chars: Vec<u16> = buf[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    let Ok(content) = String::from_utf16(&chars) else {
        return invalid_encoding(file_id, byte_count);
    };
    let extractable = true;
    ExtractedText {
        file_id: file_id.to_string(),
        content,
        encoding: "utf-16be".to_string(),
        extractable,
        byte_count,
    }
}

fn invalid_encoding(file_id: &str, byte_count: u64) -> ExtractedText {
    ExtractedText {
        file_id: file_id.into(),
        content: String::new(),
        encoding: "unsupported_encoding".into(),
        extractable: false,
        byte_count,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/extractor/text_extractor.rs"]
mod tests;
