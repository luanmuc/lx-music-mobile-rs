//! 对应原 `src/core/music/otherSourceCache.ts`：跨平台候选搜索 LRU 缓存。
//! 纯数据结构 + 显式 now；正向 5min / 负向 60s TTL 由调用方选择。

#[derive(Debug, Clone, PartialEq)]
pub struct OtherSourceCacheEntry<T> {
    pub value: T,
    pub expires_at: i64,
}

pub const OTHER_SOURCE_CACHE_TTL_MS: i64 = 5 * 60 * 1000;
pub const OTHER_SOURCE_NEGATIVE_TTL_MS: i64 = 60 * 1000;
pub const OTHER_SOURCE_CACHE_CAPACITY: usize = 50;

/// 等价于 JS `Map`（插入顺序即 LRU 顺序）。容量上限与原版一致。
#[derive(Debug, Clone)]
pub struct OtherSourceCache<T> {
    entries: Vec<(String, OtherSourceCacheEntry<T>)>,
}

impl<T> Default for OtherSourceCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> OtherSourceCache<T> {
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<T: Clone> OtherSourceCache<T> {
    pub fn read(&mut self, key: &str, now: i64) -> Option<T> {
        let idx = self.entries.iter().position(|(k, _)| k == key)?;
        if self.entries[idx].1.expires_at <= now {
            self.entries.remove(idx);
            return None;
        }
        // 命中即刷新 recency。
        let entry = self.entries.remove(idx);
        let value = entry.1.value.clone();
        self.entries.push(entry);
        Some(value)
    }

    pub fn write(&mut self, key: &str, value: T, now: i64, ttl_ms: i64) {
        if ttl_ms <= 0 {
            self.entries.retain(|(k, _)| k != key);
            return;
        }
        self.entries.retain(|(k, _)| k != key);
        self.entries.push((key.to_string(), OtherSourceCacheEntry { value, expires_at: now + ttl_ms }));
        while self.entries.len() > OTHER_SOURCE_CACHE_CAPACITY {
            self.entries.remove(0);
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_ttl_and_capacity() {
        let mut cache = OtherSourceCache::new();
        cache.write("a", 1, 1000, 5000);
        assert_eq!(cache.read("a", 5999), Some(1));
        assert_eq!(cache.read("a", 6000), None);
        cache.write("b", 2, 1000, 0);
        assert_eq!(cache.len(), 0);
        for i in 0..51 {
            cache.write(&format!("k{i}"), i, 0, 1000);
        }
        assert_eq!(cache.len(), OTHER_SOURCE_CACHE_CAPACITY);
        assert_eq!(cache.read("k0", 1), None);
        assert_eq!(cache.read("k1", 1), Some(1));
    }
}