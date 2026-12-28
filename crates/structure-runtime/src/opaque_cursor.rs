use std::{num::NonZeroUsize, sync::Mutex};

use lru::LruCache;
use rand::{rngs::OsRng, RngCore};

const NONCE_BYTES: usize = 32;
const NONCE_HEX_LEN: usize = NONCE_BYTES * 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpaqueCursorError {
    Invalid,
    Unavailable,
}

pub(crate) struct OpaqueCursorStore<T> {
    prefix: &'static str,
    token_bytes: usize,
    entries: Mutex<LruCache<String, T>>,
}

impl<T: Clone> OpaqueCursorStore<T> {
    pub(crate) fn new(prefix: &'static str, capacity: usize) -> Self {
        Self {
            prefix,
            token_bytes: prefix.len() + NONCE_HEX_LEN,
            entries: Mutex::new(LruCache::new(
                NonZeroUsize::new(capacity).expect("positive opaque cursor capacity"),
            )),
        }
    }

    pub(crate) fn load(&self, token: &str) -> Result<T, OpaqueCursorError> {
        if token.len() != self.token_bytes
            || !token.starts_with(self.prefix)
            || !token[self.prefix.len()..]
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(OpaqueCursorError::Invalid);
        }
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| OpaqueCursorError::Unavailable)?;
        entries
            .get(token)
            .cloned()
            .ok_or(OpaqueCursorError::Invalid)
    }

    pub(crate) fn issue(&self, state: T) -> Result<String, OpaqueCursorError> {
        let mut nonce = [0u8; NONCE_BYTES];
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| OpaqueCursorError::Unavailable)?;
        let token = format!("{}{}", self.prefix, hex::encode(nonce));
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| OpaqueCursorError::Unavailable)?;
        if entries.contains(&token) {
            return Err(OpaqueCursorError::Unavailable);
        }
        entries.put(token.clone(), state);
        Ok(token)
    }
}
