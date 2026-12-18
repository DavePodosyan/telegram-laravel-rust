//! Telegram bots for [Laravel Rust](https://crates.io/crates/laravel-rust), built on the
//! [`frankenstein`] Bot API client.
//!
//! You declare routes and handlers, and the crate adds the webhook and long polling, middleware,
//! typed buttons, reply keyboards, inline menus, conversations, files, inline mode, a [`Telegram`]
//! service, pacing to Telegram's flood limits, console commands for the webhook and the command
//! menu, and a test fake. The full Bot API
//! client is re-exported as [`api`], so every method and type Telegram offers is available as soon
//! as frankenstein supports it. Laravel notifications go out over Telegram with [`TelegramChannel`].
//!
//! # Quick start
//!
//! Declare the bot's routes:
//!
//! ```no_run
//! use telegram_laravel::prelude::*;
//!
//! pub fn routes(bot: &mut Bot) {
//!     bot.command("start", start);
//! }
//!
//! async fn start(ctx: Context) -> laravel::Result<()> {
//!     ctx.reply("Welcome!").await?;
//!
//!     Ok(())
//! }
//! ```
//!
//! Then register the provider in `Application::configure().with_providers(..)` in `src/app.rs`:
//!
//! ```ignore
//! // needs a full Laravel Rust application, so it can't compile standalone
//! use telegram_laravel::TelegramServiceProvider;
//!
//! providers.add(TelegramServiceProvider::routes(routes::telegram::routes));
//! ```
//!
//! Set `TELEGRAM_TOKEN`, then run `laravel telegram:run` to poll for updates.
//!
//! # Guides
//!
//! - [Installation](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/installation.md): setup, environment variables and the webhook
//! - [Routing](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/routing.md): commands, messages, callbacks and fallbacks
//! - [Handlers](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/handlers.md): the `Context`, replying and keyboards
//! - [Middleware](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/middleware.md): running code around handlers and sharing values
//! - [Buttons](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/buttons.md): typed button data, keyboards and the loading spinner
//! - [Menus](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/menus.md): messages whose text and buttons change in place
//! - [Conversations](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/conversations.md): multi-step exchanges that wait for answers
//! - [Payments](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/payments.md): Telegram Stars invoices, checks, delivery and refunds
//! - [Files](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/files.md): finding and downloading what people send
//! - [Inline mode](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/inline-mode.md): answering `@yourbot query` and chosen results
//! - [Sending messages](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/sending.md): the `Telegram` service outside handlers
//! - [Running a bot](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/running.md): polling, the webhook and command menu commands
//! - [Multiple bots](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/multiple-bots.md)
//! - [Testing](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/testing.md): simulated updates and assertions

pub use frankenstein as api;

pub mod callback_data;
mod client;
mod config;
mod console;
mod context;
mod conversation;
mod dedupe;
mod edit;
mod errors;
mod files;
mod handler;
mod inline;
mod keyboard;
mod media;
mod membership;
mod menu;
mod notification;
mod pacing;
pub mod payments;
mod pipeline;
mod polling;
mod provider;
mod reply;
mod router;
mod skill;
mod telegram;
pub mod testing;
mod webhook;

pub use callback_data::CallbackData;
pub use client::Client;
pub use config::{BotConfig, TelegramConfig};
pub use context::Context;
pub use conversation::{Conversation, Ended, Flow, start};
pub use edit::EditBuilder;
pub use errors::{ApiError, TelegramError};
pub use files::{FileKind, FileRef};
pub use handler::{DataHandler, Handler, IntoHandlerResult, Middleware, Next};
pub use inline::{InlineAnswerBuilder, InlineResult};
pub use keyboard::{Button, KeyButton, Keyboard, ReplyKeyboard};
pub use media::{Media, MediaBuilder};
pub use membership::Membership;
pub use menu::{Menu, MenuButton, MenuFlow, View, action, open};
pub use notification::{TelegramChannel, TelegramMessage};
pub use payments::{Payload, decline};
pub use provider::TelegramServiceProvider;
pub use reply::{AnswerCallbackBuilder, IntoReplyMarkup, ReplyBuilder};
pub use router::{Bot, MiddlewareScope, Route, RoutesFn};
pub use telegram::Telegram;
pub use testing::SentCall;

/// What a route file needs: `use telegram_laravel::prelude::*;`.
pub mod prelude {
    pub use crate::{
        Bot, Button, CallbackData, Context, Conversation, Ended, Flow, InlineResult, KeyButton, Keyboard, Membership,
        Menu, MenuButton, MenuFlow, Next, Payload, ReplyKeyboard, Telegram, TelegramChannel, TelegramError,
        TelegramMessage, View, action, decline, open, start,
    };
    pub use laravel::prelude::Inject;
}
