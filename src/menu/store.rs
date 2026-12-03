use std::time::Duration;

use laravel::cache;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The start of every menu's cache key and lock name.
pub(crate) const PREFIX: &str = "telegram:menu:";

/// The message a menu lives in: one message of one chat of one bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuKey {
    bot: String,
    chat_id: i64,
    message_id: i32,
}

impl MenuKey {
    pub(crate) fn new(bot: &str, chat_id: i64, message_id: i32) -> Self {
        Self {
            bot: bot.to_owned(),
            chat_id,
            message_id,
        }
    }

    pub(crate) fn bot(&self) -> &str {
        &self.bot
    }

    pub(crate) fn chat_id(&self) -> i64 {
        self.chat_id
    }

    pub(crate) fn message_id(&self) -> i32 {
        self.message_id
    }

    pub(crate) fn cache_key(&self) -> String {
        format!("{PREFIX}{}:{}:{}", self.bot, self.chat_id, self.message_id)
    }

    pub(crate) fn lock_name(&self) -> String {
        format!("{}:lock", self.cache_key())
    }
}

/// A menu as stored in the cache: its name, who may tap it, and its fields as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub name: String,
    pub owner: u64,
    pub state: Value,
}

/// The menu saved for the message, deleting a cached value that isn't one, such as one a later version wrote.
pub(crate) async fn load(key: &MenuKey) -> laravel::Result<Option<Saved>> {
    let Some(value) = cache::get::<Value>(&key.cache_key()).await? else {
        return Ok(None);
    };

    if let Ok(saved) = serde_json::from_value(value) {
        return Ok(Some(saved));
    }

    tracing::warn!(
        bot = key.bot(),
        key = key.cache_key(),
        "Dropping a cached value that isn't a saved Telegram menu and treating the menu as expired; check that nothing else writes keys starting with telegram:menu:"
    );
    delete(key).await?;

    Ok(None)
}

/// Stores `saved` for `lifetime`, replacing what was there.
pub(crate) async fn save(key: &MenuKey, saved: &Saved, lifetime: Duration) -> laravel::Result<()> {
    cache::put(&key.cache_key(), saved, lifetime).await
}

pub(crate) async fn delete(key: &MenuKey) -> laravel::Result<()> {
    cache::forget(&key.cache_key()).await?;

    Ok(())
}
