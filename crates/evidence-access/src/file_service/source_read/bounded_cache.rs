use lru::LruCache;
use std::{borrow::Borrow, hash::Hash, mem::size_of, num::NonZeroUsize};

use super::cache_weight::CacheWeight;

pub(crate) struct BoundedCache<K, V> {
    entries: LruCache<K, (V, usize)>,
    maximum_bytes: usize,
    bytes: usize,
}

impl<K: Eq + Hash + CacheWeight, V: CacheWeight> BoundedCache<K, V> {
    pub(crate) fn new(capacity: usize, maximum_bytes: usize) -> Self {
        Self {
            entries: LruCache::new(
                NonZeroUsize::new(capacity).expect("cache capacity is positive"),
            ),
            maximum_bytes,
            bytes: 0,
        }
    }

    pub(crate) fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.entries.get(key).map(|(value, _)| value)
    }

    pub(crate) fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.entries.get_mut(key).map(|(value, _)| value)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        let bytes = size_of::<(K, V, usize)>()
            + 6 * size_of::<usize>()
            + key.heap_bytes()
            + value.heap_bytes();
        self.remove(&key);
        if bytes > self.maximum_bytes {
            return;
        }
        while self.bytes > self.maximum_bytes - bytes {
            let (_, (_, removed_bytes)) =
                self.entries.pop_lru().expect("cache owns recorded bytes");
            self.bytes -= removed_bytes;
        }
        if let Some((_, (_, removed_bytes))) = self.entries.push(key, (value, bytes)) {
            self.bytes -= removed_bytes;
        }
        self.bytes += bytes;
    }

    pub(crate) fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let (value, bytes) = self.entries.pop(key)?;
        self.bytes -= bytes;
        Some(value)
    }

    pub(crate) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.entries.contains(key)
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, (value, _))| value)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.entries.iter().map(|(key, (value, _))| (key, value))
    }
}
