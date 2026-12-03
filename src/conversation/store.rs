use std::time::Duration;

use laravel::cache;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Context;

/// The start of every conversation's cache key and lock name.
pub(crate) const PREFIX: &str = "telegram:conversation:";

/// Who a conversation belongs to: one person in one chat (and forum topic) of one bot.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationKey {
    bot: String,
    chat_id: i64,
    topic_id: i32,
    user_id: u64,
}

impl ConversationKey {
    #[doc(hidden)]
    pub fn new(bot: &str, chat_id: i64, topic_id: i32, user_id: u64) -> Self {
        Self {
            bot: bot.to_owned(),
            chat_id,
            topic_id,
            user_id,
        }
    }

    /// The key for this update, or `None` unless it is a message or button press with a sender and a chat.
    pub(crate) fn for_update(ctx: &Context) -> Option<Self> {
        use frankenstein::updates::UpdateContent;

        if !matches!(
            ctx.update().content,
            UpdateContent::Message(_) | UpdateContent::CallbackQuery(_)
        ) {
            return None;
        }

        let user_id = ctx.from().ok()?.id;
        let chat_id = ctx.chat_id().ok()?;

        Some(Self::new(ctx.bot_name(), chat_id, ctx.topic_id().unwrap_or(0), user_id))
    }

    pub(crate) fn bot(&self) -> &str {
        &self.bot
    }

    #[doc(hidden)]
    pub fn cache_key(&self) -> String {
        format!(
            "{PREFIX}{}:{}:{}:{}",
            self.bot, self.chat_id, self.topic_id, self.user_id
        )
    }

    #[doc(hidden)]
    pub fn lock_name(&self) -> String {
        format!("{}:lock", self.cache_key())
    }
}

/// A conversation as stored in the cache: its name and its fields as JSON.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub state: Value,
}

/// The person's saved conversation, deleting a cached value that isn't one, such as one a later version wrote.
#[doc(hidden)]
pub async fn load(key: &ConversationKey) -> laravel::Result<Option<Saved>> {
    let Some(value) = cache::get::<Value>(&key.cache_key()).await? else {
        return Ok(None);
    };

    if let Ok(saved) = serde_json::from_value(value) {
        return Ok(Some(saved));
    }

    tracing::warn!(
        bot = key.bot(),
        key = key.cache_key(),
        "Dropping a cached value that isn't a saved Telegram conversation and routing the update normally; check that nothing else writes keys starting with telegram:conversation:"
    );
    delete(key).await?;

    Ok(None)
}

/// Stores `saved` for `lifetime`, replacing what was there.
#[doc(hidden)]
pub async fn save(key: &ConversationKey, saved: &Saved, lifetime: Duration) -> laravel::Result<()> {
    cache::put(&key.cache_key(), saved, lifetime).await
}

#[doc(hidden)]
pub async fn delete(key: &ConversationKey) -> laravel::Result<()> {
    cache::forget(&key.cache_key()).await?;

    Ok(())
}
