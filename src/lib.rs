//! Telegram bots for Laravel Rust, built on the [`frankenstein`] Bot API client.
//!
//! The full Bot API client is re-exported as [`api`], so every method and type
//! Telegram offers is available as soon as frankenstein supports it.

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
mod keyboard;
mod menu;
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
pub use keyboard::{Button, Keyboard};
pub use menu::{Menu, MenuButton, MenuFlow, View, action, open};
pub use payments::{Payload, decline};
pub use provider::TelegramServiceProvider;
pub use reply::{AnswerCallbackBuilder, IntoReplyMarkup, ReplyBuilder};
pub use router::{Bot, MiddlewareScope, Route, RoutesFn};
pub use telegram::Telegram;
pub use testing::SentCall;

/// What a route file needs: `use telegram_laravel::prelude::*;`.
pub mod prelude {
    pub use crate::{
        Bot, Button, CallbackData, Context, Conversation, Ended, Flow, Keyboard, Menu, MenuButton, MenuFlow, Next,
        Payload, Telegram, TelegramError, View, action, decline, open, start,
    };
    pub use laravel::prelude::Inject;
}
