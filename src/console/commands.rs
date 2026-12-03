use frankenstein::AsyncTelegramApi;
use frankenstein::methods::{DeleteMyCommandsParams, SetMyCommandsParams};
use frankenstein::types::BotCommand;
use laravel::console::{Console, command};
use laravel::container::Inject;

use super::select;
use crate::Telegram;
use crate::client::describe;
use crate::config::BotConfig;
use crate::webhook::Routers;

const MAX_COMMANDS: usize = 100;
const MAX_DESCRIPTION: usize = 256;
const MAX_NAME: usize = 32;

/// Send a bot's command menu to Telegram, from the descriptions on its command routes.
///
/// Commands without a `.description(..)` stay out of the menu. A bot with no described commands
/// has its menu cleared.
#[command("telegram:commands:sync")]
pub async fn sync_commands(
    /// The bot whose menu to sync. `default` unless given.
    bot: Option<String>,
    /// Show the menu without sending it.
    #[arg(long)]
    dry_run: bool,
    /// Sync the menu of every registered bot.
    #[arg(long)]
    all: bool,
    console: &mut Console,
    telegram: Inject<Telegram>,
    routers: Inject<Routers>,
) -> laravel::Result<u8> {
    let Some(bots) = select(console, bot, all) else {
        return Ok(1);
    };

    let mut status = 0;

    for bot in &bots {
        let Some(routes) = routers.0.get(&bot.name) else {
            continue;
        };

        let commands = routes.menu_commands();

        if let Err(message) = validate(&commands) {
            console.error(format!("The `{}` bot's command menu isn't valid: {message}", bot.name));
            status = 1;

            continue;
        }

        if let Err(message) = sync(console, &telegram, bot, &commands, dry_run).await {
            console.error(message);
            status = 1;
        }
    }

    Ok(status)
}

async fn sync(
    console: &mut Console,
    telegram: &Telegram,
    bot: &BotConfig,
    commands: &[(String, String)],
    dry_run: bool,
) -> Result<(), String> {
    let name = &bot.name;
    let client = telegram.bot(name);

    if commands.is_empty() {
        if dry_run {
            console.line(format!(
                "Dry run: no command of the `{name}` bot has a description, so its menu would be cleared."
            ));

            return Ok(());
        }

        client
            .delete_my_commands(&DeleteMyCommandsParams::builder().build())
            .await
            .map_err(|error| failed(bot, &error))?;

        console.success(format!(
            "No command of the `{name}` bot has a description, so its menu is now empty. Add .description(..) to a command route to list it."
        ));

        return Ok(());
    }

    if dry_run {
        console.line(format!("Dry run: the `{name}` bot's menu would be:"));
    } else {
        let menu = commands
            .iter()
            .map(|(command, description)| BotCommand::builder().command(command).description(description).build())
            .collect();

        client
            .set_my_commands(&SetMyCommandsParams::builder().commands(menu).build())
            .await
            .map_err(|error| failed(bot, &error))?;

        console.success(format!("Synced the `{name}` bot's menu:"));
    }

    for (command, description) in commands {
        console.line(format!("  /{command} - {description}"));
    }

    Ok(())
}

fn failed(bot: &BotConfig, error: &frankenstein::Error) -> String {
    let text = format!(
        "Telegram didn't accept the `{}` bot's command menu: {}",
        bot.name,
        describe(error)
    );

    match bot.token() {
        Some(token) => text.replace(token, "<token>"),
        None => text,
    }
}

/// Checks Telegram's rules for a command menu, naming the first command that breaks one.
fn validate(commands: &[(String, String)]) -> Result<(), String> {
    if commands.len() > MAX_COMMANDS {
        return Err(format!(
            "it has {} described commands and Telegram allows {MAX_COMMANDS}. Remove some .description(..) calls.",
            commands.len()
        ));
    }

    for (index, (name, description)) in commands.iter().enumerate() {
        if commands[..index].iter().any(|(earlier, _)| earlier == name) {
            return Err(format!(
                "`/{name}` has a description on more than one route; keep it on one."
            ));
        }

        let length = name.chars().count();

        if !(1..=MAX_NAME).contains(&length) || !name.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_')) {
            return Err(format!(
                "`{name}` isn't a name Telegram accepts. Menu commands are 1 to {MAX_NAME} characters of lowercase letters, digits and `_`. Rename it, or drop its .description(..) to keep it out of the menu."
            ));
        }

        if description.trim().is_empty() {
            return Err(format!(
                "the description of `{name}` is blank. Telegram wants 1 to {MAX_DESCRIPTION} characters."
            ));
        }

        let length = description.chars().count();

        if length > MAX_DESCRIPTION {
            return Err(format!(
                "the description of `{name}` is {length} characters. Telegram wants 1 to {MAX_DESCRIPTION}."
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(name: &str, description: &str) -> Vec<(String, String)> {
        vec![(name.to_owned(), description.to_owned())]
    }

    #[test]
    fn an_empty_name_breaks_the_length_rule() {
        let error = validate(&menu("", "Nameless")).unwrap_err();

        assert!(error.contains("1 to 32 characters"), "{error}");
    }

    #[test]
    fn a_whitespace_description_is_blank() {
        let error = validate(&menu("start", "   ")).unwrap_err();

        assert!(error.contains("the description of `start` is blank"), "{error}");
    }
}
