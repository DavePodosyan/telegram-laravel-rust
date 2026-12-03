use frankenstein::AsyncTelegramApi;
use frankenstein::methods::{DeleteWebhookParams, SetWebhookParams};
use frankenstein::types::AllowedUpdate;
use frankenstein::updates::WebhookInfo;
use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::time::Timestamp;

use super::run::parse_allowed_updates;
use crate::Telegram;
use crate::client::{describe, mask_token};
use crate::config::{BotConfig, TelegramConfig, env_prefix};
use crate::webhook::webhook;

/// Point Telegram at this application's webhook, with the bot's webhook secret.
///
/// The URL is `APP_URL` followed by the package's webhook route, unless `--url` is given.
#[command("telegram:webhook:set")]
pub async fn set_webhook(
    /// The bot whose webhook to set. `default` unless given.
    bot: Option<String>,
    /// Use this https:// URL instead of the webhook route under `APP_URL`.
    #[arg(long)]
    url: Option<String>,
    /// Drop the updates Telegram is holding for the bot.
    #[arg(long)]
    drop_pending: bool,
    /// Ask only for these update types, such as `message,callback_query`. Telegram's own default otherwise.
    #[arg(long, value_delimiter = ',', value_name = "TYPES")]
    allowed_updates: Vec<String>,
    /// The most connections Telegram opens at once to deliver updates, from 1 to 100.
    #[arg(long, value_name = "N")]
    max_connections: Option<u32>,
    /// Set the webhook of every registered bot.
    #[arg(long)]
    all: bool,
    console: &mut Console,
    telegram: Inject<Telegram>,
) -> laravel::Result<u8> {
    if all && url.is_some() {
        console.error("--url sets one bot's webhook. Leave it out with --all, so each bot gets its own route.");

        return Ok(1);
    }

    let Some(bots) = select(console, bot, all) else {
        return Ok(1);
    };

    let allowed_updates = match parse_allowed_updates(&allowed_updates) {
        Ok(allowed_updates) => allowed_updates,
        Err(message) => {
            console.error(message);

            return Ok(1);
        }
    };

    let options = SetOptions {
        url,
        drop_pending,
        allowed_updates,
        max_connections,
    };
    let mut status = 0;

    for bot in &bots {
        match set(&telegram, bot, &options).await {
            Ok(url) => console.success(redact(bot, &format!("Set the `{}` bot's webhook to {url}.", bot.name))),
            Err(message) => {
                console.error(redact(bot, &message));
                status = 1;
            }
        }
    }

    Ok(status)
}

/// Show what Telegram knows about a bot's webhook.
#[command("telegram:webhook:info")]
pub async fn webhook_info(
    /// The bot to show. `default` unless given.
    bot: Option<String>,
    /// Show every registered bot.
    #[arg(long)]
    all: bool,
    console: &mut Console,
    telegram: Inject<Telegram>,
) -> laravel::Result<u8> {
    let Some(bots) = select(console, bot, all) else {
        return Ok(1);
    };

    let mut status = 0;

    for (index, bot) in bots.iter().enumerate() {
        if index > 0 {
            console.new_line();
        }

        match telegram.bot(&bot.name).get_webhook_info().await {
            Ok(response) => {
                for line in format_info(bot, &response.result) {
                    console.line(redact(bot, &line));
                }
            }
            Err(error) => {
                console.error(redact(
                    bot,
                    &format!(
                        "Couldn't get the `{}` bot's webhook from Telegram: {}",
                        bot.name,
                        describe(&error)
                    ),
                ));
                status = 1;
            }
        }
    }

    Ok(status)
}

/// Remove a bot's webhook, so the bot can poll with `telegram:run` instead.
#[command("telegram:webhook:remove")]
pub async fn remove_webhook(
    /// The bot whose webhook to remove. `default` unless given.
    bot: Option<String>,
    /// Drop the updates Telegram is holding for the bot.
    #[arg(long)]
    drop_pending: bool,
    /// Remove the webhook of every registered bot.
    #[arg(long)]
    all: bool,
    console: &mut Console,
    telegram: Inject<Telegram>,
) -> laravel::Result<u8> {
    let Some(bots) = select(console, bot, all) else {
        return Ok(1);
    };

    let params = DeleteWebhookParams::builder()
        .maybe_drop_pending_updates(drop_pending.then_some(true))
        .build();
    let pending = if drop_pending {
        "Its pending updates were dropped."
    } else {
        "Its pending updates are kept."
    };
    let mut status = 0;

    for bot in &bots {
        match telegram.bot(&bot.name).delete_webhook(&params).await {
            Ok(_) => console.success(format!("Removed the `{}` bot's webhook. {pending}", bot.name)),
            Err(error) => {
                console.error(redact(
                    bot,
                    &format!(
                        "Telegram didn't remove the `{}` bot's webhook: {}",
                        bot.name,
                        describe(&error)
                    ),
                ));
                status = 1;
            }
        }
    }

    Ok(status)
}

struct SetOptions {
    url: Option<String>,
    drop_pending: bool,
    allowed_updates: Option<Vec<AllowedUpdate>>,
    max_connections: Option<u32>,
}

/// Sets the bot's webhook and returns its URL, or says why it can't.
async fn set(telegram: &Telegram, bot: &BotConfig, options: &SetOptions) -> Result<String, String> {
    let name = &bot.name;
    let prefix = env_prefix(name);

    if bot.token().is_none() {
        return Err(format!("Set {prefix}TOKEN to use the `{name}` Telegram bot."));
    }

    let Some(secret) = bot.webhook_secret() else {
        return Err(format!(
            "The `{name}` bot has no webhook secret, so anyone could send it forged updates. Set {prefix}WEBHOOK_SECRET to a random string of letters, digits, `_` and `-`, then run this again."
        ));
    };

    let url = match &options.url {
        Some(url) => url.clone(),
        None => laravel::url::route(webhook, name.as_str()).map_err(|error| error.to_string())?,
    };

    if !url.starts_with("https://") {
        return Err(format!(
            "Telegram only delivers webhooks to https:// URLs, and {} isn't one. Set APP_URL to the application's public https:// address, or pass --url=https://….",
            mask_token(&url)
        ));
    }

    let params = SetWebhookParams::builder()
        .url(url.clone())
        .secret_token(secret.to_owned())
        .maybe_drop_pending_updates(options.drop_pending.then_some(true))
        .maybe_allowed_updates(options.allowed_updates.clone())
        .maybe_max_connections(options.max_connections)
        .build();

    telegram
        .bot(name)
        .set_webhook(&params)
        .await
        .map_err(|error| format!("Telegram didn't set the `{name}` bot's webhook: {}", describe(&error)))?;

    Ok(mask_token(&url))
}

/// The lines `telegram:webhook:info` prints for one bot.
fn format_info(bot: &BotConfig, info: &WebhookInfo) -> Vec<String> {
    let telegram_default = || "Telegram's default".to_owned();

    let url = if info.url.is_empty() {
        "none (polling)".to_owned()
    } else {
        info.url.clone()
    };

    let last_error = match (&info.last_error_message, info.last_error_date) {
        (None, _) => "none".to_owned(),
        (Some(message), None) => message.clone(),
        (Some(message), Some(date)) => match i64::try_from(date)
            .ok()
            .and_then(|date| Timestamp::from_second(date).ok())
        {
            Some(date) => format!("{message} (at {date})"),
            None => message.clone(),
        },
    };

    let max_connections = info
        .max_connections
        .map_or_else(telegram_default, |max| max.to_string());

    let allowed_updates = info.allowed_updates.as_ref().map_or_else(telegram_default, |updates| {
        updates
            .iter()
            .filter_map(|update| serde_json::to_value(update).ok())
            .filter_map(|update| update.as_str().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(", ")
    });

    let secret = if bot.webhook_secret().is_some() { "yes" } else { "no" };

    vec![
        format!("Bot: {}", bot.name),
        format!("URL: {url}"),
        format!("Pending updates: {}", info.pending_update_count),
        format!("Last error: {last_error}"),
        format!("Max connections: {max_connections}"),
        format!("Allowed updates: {allowed_updates}"),
        format!("Secret configured: {secret}"),
    ]
}

/// The bots to act on: every registered bot with `--all`, else the named one or `default`.
fn select(console: &mut Console, bot: Option<String>, all: bool) -> Option<Vec<BotConfig>> {
    let config = laravel::config();
    let bots = &config.section::<TelegramConfig>().bots;

    if all {
        if let Some(bot) = bot {
            console.error(format!(
                "Pass a bot name or --all, not both. Run it with `{bot}` alone, or with --all for every bot."
            ));

            return None;
        }

        return Some(bots.clone());
    }

    let name = bot.unwrap_or_else(|| "default".to_owned());

    if let Some(bot) = bots.iter().find(|bot| bot.name == name) {
        return Some(vec![bot.clone()]);
    }

    let mut names: Vec<_> = bots.iter().map(|bot| bot.name.as_str()).collect();
    names.sort_unstable();

    console.error(format!(
        "No Telegram bot named `{name}` is registered. Registered bots: {}.",
        names.join(", ")
    ));

    None
}

/// `text` with the bot's token and webhook secret hidden, however Telegram or a URL carried them.
fn redact(bot: &BotConfig, text: &str) -> String {
    let mut text = mask_token(text);

    if let Some(token) = bot.token() {
        text = text.replace(token, "<token>");
    }

    if let Some(secret) = bot.webhook_secret() {
        text = text.replace(secret, "<secret>");
    }

    text
}
