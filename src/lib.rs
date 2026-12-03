//! Telegram bots for Laravel Rust, built on the [`frankenstein`] Bot API client.
//!
//! The full Bot API client is re-exported as [`api`], so every method and type
//! Telegram offers is available as soon as frankenstein supports it.

pub use frankenstein as api;

mod config;
mod webhook;

pub use config::TelegramConfig;
pub use webhook::webhook;

use frankenstein::client_reqwest::Bot;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub struct TelegramServiceProvider;

impl ServiceProvider for TelegramServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| {
            let config = app.config().section::<TelegramConfig>();
            let token = config
                .token()
                .ok_or_else(|| laravel::abort_with(500, "Set TELEGRAM_TOKEN to use the Telegram bot."))?;

            Ok(Bot::new(token))
        });

        app.routing().api(|route| {
            route.post("/telegram/webhook", webhook);
        });
    }
}
