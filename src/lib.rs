//! Telegram bots for Laravel Rust, built on the [`frankenstein`] Bot API client.
//!
//! The full Bot API client is re-exported as [`api`], so every method and type
//! Telegram offers is available as soon as frankenstein supports it.

pub use frankenstein as api;

mod config;
mod provider;
mod router;

pub use config::{BotConfig, TelegramConfig};
pub use provider::TelegramServiceProvider;
pub use router::{Bot, RoutesFn};
