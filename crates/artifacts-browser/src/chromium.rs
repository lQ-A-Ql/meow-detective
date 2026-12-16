//! Chromium-based browser artifact parsers (Chrome, Edge, Brave, Opera, etc.).
//!
//! Each stable artifact family owns its parser while SQLite and timestamp
//! handling remain shared implementation details.

pub(crate) mod cookies;
pub(crate) mod downloads;
mod history;
mod passwords;
mod session;
mod sqlite;
pub(crate) mod time;
mod types;

pub use cookies::{is_likely_encrypted, parse_chrome_cookies, parse_chrome_cookies_with_decryptor};
pub use downloads::DownloadRow;
pub use history::parse_chrome_history;
pub use passwords::parse_chrome_passwords;
pub(crate) use passwords::parse_chrome_passwords_from_connection;
pub use passwords::parse_chrome_passwords_with_decryptor;
pub use session::parse_chrome_session;
pub use time::webkit_time_to_dt;
pub use types::BrowserDecryptionStatus;
pub use types::{BrowserCookie, BrowserDownload, BrowserPassword, BrowserSessionTab, BrowserVisit};

#[cfg(test)]
#[path = "../tests/unit/chromium.rs"]
mod tests;
