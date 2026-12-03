//! Multi-step conversations whose state lives in the Laravel cache.

mod dispatch;
mod registry;
pub(crate) mod store;

use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Context;

pub(crate) use dispatch::{CacheUnavailable, beside, handle_update, is_busy, is_cache_unavailable, locked};
pub(crate) use registry::Registered;
#[doc(hidden)]
pub use store::{ConversationKey, Saved};

/// What a conversation step wants to happen next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Keep the conversation, with its fields as the step left them, and wait for the next message.
    Wait,
    /// Finish the conversation and forget its state.
    End,
    /// Let the bot's routes handle this update, and keep the conversation as it was.
    Pass,
}

/// Why a conversation stopped without finishing on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// A command, button or `ends_conversation()` route took over.
    Interrupted,
    /// A handler called `ctx.end_conversation()`.
    Cancelled,
    /// Another conversation started in its place.
    Replaced,
}

/// A multi-step exchange with one person, kept in the cache between messages.
///
/// The struct's fields are the state; they are saved as JSON after every step that returns [`Flow::Wait`].
pub trait Conversation: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Names this conversation in the cache. Give each conversation of a bot its own.
    const NAME: &'static str;

    /// How long the conversation waits for the next message before it is forgotten.
    const TIMEOUT: Duration = Duration::from_secs(3600);

    /// Whether commands and buttons reach the conversation instead of interrupting it.
    const CAPTURES_EVERYTHING: bool = false;

    /// Runs when the conversation begins.
    fn start(&mut self, ctx: Context) -> impl Future<Output = laravel::Result<Flow>> + Send;

    /// Runs for each update the person sends while the conversation is active.
    fn handle(&mut self, ctx: Context) -> impl Future<Output = laravel::Result<Flow>> + Send;

    /// Runs when the conversation stops without returning [`Flow::End`].
    fn ended(&mut self, ctx: Context, reason: Ended) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (ctx, reason);

        async { Ok(()) }
    }
}

/// A handler that starts `C::default()`: `bot.command("signup", start::<Signup>)`.
pub async fn start<C: Conversation + Default>(ctx: Context) -> laravel::Result<()> {
    ctx.start(C::default()).await
}

/// A start or end recorded on the [`Context`], applied once the update has been handled without an error.
pub(crate) enum Intent {
    Start {
        name: &'static str,
        state: Value,
        timeout: Duration,
    },
    /// Ends the person's conversation, telling it why unless its own step recorded this.
    End(Ended),
}
