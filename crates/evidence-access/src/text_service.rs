//! 文本提取服务
//!
//! 提供文本编码检测、解码与预览提取支持。

use encoding_rs::{Encoding, GBK, UTF_16BE, UTF_16LE, UTF_8};
use std::io::Read;

/// 编码检测结果
#[derive(Debug, Clone)]
pub struct EncodingInfo {
    pub encoding: &'static Encoding,
    pub name: String,
}

/// 文本预览结果
#[derive(Debug, Clone)]
pub struct TextPreview {
    pub content: String,
    pub encoding: String,
    pub is_truncated: bool,
    pub line_count: usize,
    pub is_binary: bool,
    /// Programming language for syntax highlighting
    pub language: Option<String>,
}

/// 文本提取服务
pub struct TextService;

impl TextService {
    /// 检测文本编码
    pub fn detect_encoding(data: &[u8]) -> EncodingInfo {
        if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return EncodingInfo {
                encoding: UTF_8,
                name: "UTF-8 BOM".to_string(),
            };
        }
        if data.starts_with(&[0xFF, 0xFE]) {
            return EncodingInfo {
                encoding: UTF_16LE,
                name: "UTF-16 LE".to_string(),
            };
        }
        if data.starts_with(&[0xFE, 0xFF]) {
            return EncodingInfo {
                encoding: UTF_16BE,
                name: "UTF-16 BE".to_string(),
            };
        }

        if std::str::from_utf8(data).is_ok() {
            return EncodingInfo {
                encoding: UTF_8,
                name: "UTF-8".to_string(),
            };
        }

        // 尝试 GBK (中文环境常见)
        let (decoded, _, errors) = GBK.decode(data);
        if !errors {
            let has_chinese = decoded.chars().any(|c| {
                ('\u{4E00}'..='\u{9FFF}').contains(&c)
                    || ('\u{3400}'..='\u{4DBF}').contains(&c)
                    || ('\u{3000}'..='\u{303F}').contains(&c)
                    || ('\u{FF00}'..='\u{FFEF}').contains(&c)
            });

            if has_chinese {
                return EncodingInfo {
                    encoding: GBK,
                    name: "GBK".to_string(),
                };
            }
        }

        // 尝试 Shift-JIS (日文)
        let (decoded_sjis, _, errors_sjis) = encoding_rs::SHIFT_JIS.decode(data);
        if !errors_sjis {
            let has_japanese = decoded_sjis.chars().any(|c| {
                ('\u{3040}'..='\u{309F}').contains(&c) || ('\u{30A0}'..='\u{30FF}').contains(&c)
            });
            if has_japanese {
                return EncodingInfo {
                    encoding: encoding_rs::SHIFT_JIS,
                    name: "Shift-JIS".to_string(),
                };
            }
        }

        // 尝试 EUC-KR (韩文)
        let (decoded_kr, _, errors_kr) = encoding_rs::EUC_KR.decode(data);
        if !errors_kr {
            let has_korean = decoded_kr
                .chars()
                .any(|c| ('\u{AC00}'..='\u{D7AF}').contains(&c));
            if has_korean {
                return EncodingInfo {
                    encoding: encoding_rs::EUC_KR,
                    name: "EUC-KR".to_string(),
                };
            }
        }

        // 回退到 Latin-1
        EncodingInfo {
            encoding: encoding_rs::WINDOWS_1252,
            name: "Windows-1252".to_string(),
        }
    }

    /// 解码文本
    pub fn decode_text(data: &[u8], encoding: &'static Encoding) -> String {
        let (decoded, _, _) = encoding.decode(data);
        decoded.into_owned()
    }

    /// 提取文本预览
    pub fn extract_text_preview(
        reader: &mut dyn Read,
        max_bytes: usize,
    ) -> std::io::Result<TextPreview> {
        let mut buffer = vec![0u8; max_bytes];
        let bytes_read = reader.read(&mut buffer)?;
        buffer.truncate(bytes_read);

        let text_status = evidence_core::classify_text_bytes(&buffer, None);
        if matches!(
            text_status,
            evidence_core::TextContentStatus::Binary
                | evidence_core::TextContentStatus::UnsupportedEncoding
        ) {
            return Ok(TextPreview {
                content: String::new(),
                encoding: if text_status == evidence_core::TextContentStatus::Binary {
                    "binary".to_string()
                } else {
                    "unsupported_encoding".to_string()
                },
                is_truncated: false,
                line_count: 0,
                is_binary: true,
                language: None,
            });
        }

        let encoding_info = Self::detect_encoding(&buffer);
        let text = Self::decode_text(&buffer, encoding_info.encoding);
        let is_truncated = bytes_read >= max_bytes;
        let line_count = text.lines().count();

        Ok(TextPreview {
            content: text,
            encoding: encoding_info.name,
            is_truncated,
            line_count,
            is_binary: false,
            language: None,
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/text_service.rs"]
mod tests;
