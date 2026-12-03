use std::time::Duration;

use laravel::cache;

/// A cache store that is down: reads fail, and so do locks unless `locks_work`.
pub struct Outage {
    pub locks_work: bool,
    pub memory: cache::MemoryStore,
}

impl cache::Store for Outage {
    async fn get(&self, _: &str) -> laravel::Result<Option<String>> {
        Err(laravel::Error::msg("the cache is down"))
    }

    async fn put(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<()> {
        cache::Store::put(&self.memory, key, value, ttl).await
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        cache::Store::add(&self.memory, key, value, ttl).await
    }

    async fn increment(&self, key: &str, by: i64) -> laravel::Result<Option<i64>> {
        cache::Store::increment(&self.memory, key, by).await
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        cache::Store::forget(&self.memory, key).await
    }

    async fn flush(&self) -> laravel::Result<()> {
        cache::Store::flush(&self.memory).await
    }

    async fn acquire_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        if !self.locks_work {
            return Err(laravel::Error::msg("the cache is down"));
        }

        cache::Store::acquire_lock(&self.memory, name, owner, ttl).await
    }

    async fn release_lock(&self, name: &str, owner: &str) -> laravel::Result<bool> {
        cache::Store::release_lock(&self.memory, name, owner).await
    }
}
