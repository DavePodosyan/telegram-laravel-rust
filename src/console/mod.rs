mod commands;
mod install;
mod run;
mod webhook;

use laravel::console::Console;

use crate::config::{BotConfig, TelegramConfig};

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

        if bots.is_empty() {
            console.warn(
                "No Telegram bots are registered, so there is nothing to do. Register one with TelegramServiceProvider::routes(..) or .bot(..).",
            );
        }

        return Some(bots.clone());
    }

    let name = bot.unwrap_or_else(|| "default".to_owned());

    if let Some(bot) = bots.iter().find(|bot| bot.name == name) {
        return Some(vec![bot.clone()]);
    }

    unknown_bot(console, &name, bots.iter().map(|bot| bot.name.as_str()));

    None
}

/// Says no bot is named `name` and lists the `registered` ones.
fn unknown_bot<'a>(console: &mut Console, name: &str, registered: impl Iterator<Item = &'a str>) {
    let mut names: Vec<_> = registered.collect();
    names.sort_unstable();

    console.error(format!(
        "No Telegram bot named `{name}` is registered. Registered bots: {}.",
        names.join(", ")
    ));
}
