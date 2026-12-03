use frankenstein::types::AllowedUpdate;
use laravel::console::{Console, command};
use laravel::container::Inject;
use serde_json::Value;

use crate::Telegram;
use crate::polling::{self, Options, Stop};
use crate::webhook::Routers;

/// Poll Telegram for a bot's updates and handle them, without a webhook.
///
/// Each update runs through the same routes, conversations and menus as the webhook. Stop with
/// Ctrl+C: the updates in progress finish and are confirmed first.
#[command("telegram:run", long_running)]
pub async fn run_bot(
    /// The bot to poll.
    #[arg(default_value = "default")]
    bot: String,
    /// Remove the bot's webhook first, keeping its pending updates.
    #[arg(long)]
    delete_webhook: bool,
    /// Ask only for these update types, such as `message,callback_query`. Telegram's own default otherwise.
    #[arg(long, value_delimiter = ',', value_name = "TYPES")]
    allowed_updates: Vec<String>,
    /// Handle the pending updates once without waiting, confirm them, and exit. Useful for cron and tests.
    #[arg(long)]
    once: bool,
    console: &mut Console,
    telegram: Inject<Telegram>,
    routers: Inject<Routers>,
) -> laravel::Result<u8> {
    let Some(routes) = routers.0.get(&bot) else {
        let mut names: Vec<_> = routers.0.keys().map(String::as_str).collect();
        names.sort_unstable();

        console.error(format!(
            "No Telegram bot named `{bot}` is registered. Registered bots: {}.",
            names.join(", ")
        ));

        return Ok(1);
    };

    let allowed_updates = match parse_allowed_updates(&allowed_updates) {
        Ok(allowed_updates) => allowed_updates,
        Err(message) => {
            console.error(message);

            return Ok(1);
        }
    };

    let options = Options {
        delete_webhook,
        allowed_updates,
        once,
    };
    let stop = Stop::trap(console)?;

    Ok(polling::run(console, routes, &telegram.bot(&bot), options, stop).await)
}

pub(super) fn parse_allowed_updates(names: &[String]) -> Result<Option<Vec<AllowedUpdate>>, String> {
    if names.is_empty() {
        return Ok(None);
    }

    names
        .iter()
        .map(|name| {
            serde_json::from_value(Value::String(name.trim().to_owned())).map_err(|_| {
                format!(
                    "`{name}` isn't a Telegram update type. Use names from the Bot API's `allowed_updates`, such as message,callback_query."
                )
            })
        })
        .collect::<Result<_, _>>()
        .map(Some)
}
