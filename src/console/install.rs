use std::path::Path;

use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::config::{TelegramConfig, env_prefix};
use crate::skill::{FILES, SkillFile};
use crate::webhook::Routers;

const SKILL_DIR: &str = ".agents/skills/telegram-laravel";

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Missing,
    Unchanged,
    Differs,
}

/// Write the telegram-laravel agent skill to `.agents/skills/telegram-laravel/`.
///
/// Files that differ from this version's skill are left alone unless `--force` is passed. Run it
/// again with `--force` after upgrading the crate.
#[command("telegram:install")]
pub async fn install(
    /// Replace skill files that differ from this version's skill.
    #[arg(long)]
    force: bool,
    console: &mut Console,
    routers: Inject<Routers>,
) -> laravel::Result<u8> {
    let dir = laravel::config().app.base_path.join(SKILL_DIR);

    let mut files = Vec::new();

    for file in &FILES {
        let state = match std::fs::read(dir.join(file.path)) {
            Ok(contents) if contents == file.contents.as_bytes() => State::Unchanged,
            Ok(_) => State::Differs,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::Missing,
            Err(error) => return Err(error.into()),
        };
        files.push((file, state));
    }

    let differing: Vec<_> = files
        .iter()
        .filter(|(_, state)| *state == State::Differs)
        .map(|(file, _)| *file)
        .collect();

    if !differing.is_empty() && !force {
        for file in &differing {
            console.line(format!("differs {SKILL_DIR}/{}", file.path));
        }

        console.error(blocked(&differing));

        return Ok(1);
    }

    for (file, state) in files {
        let verb = match state {
            State::Missing => "created",
            State::Unchanged => "unchanged",
            State::Differs => "replaced",
        };

        if state != State::Unchanged {
            write(&dir, file)?;
        }
        set_mode(&dir, file)?;

        console.line(format!("{verb} {SKILL_DIR}/{}", file.path));
    }

    next_steps(console, &routers);

    Ok(0)
}

fn blocked(differing: &[&SkillFile]) -> String {
    let names: Vec<_> = differing
        .iter()
        .map(|file| format!("`{SKILL_DIR}/{}`", file.path))
        .collect();

    match names.as_slice() {
        [name] => format!(
            "{name} differs from this version's skill: your edits, or an older version. Pass --force to replace it."
        ),
        names => format!(
            "{} differ from this version's skill: your edits, or an older version. Pass --force to replace them.",
            names.join(" and ")
        ),
    }
}

fn write(dir: &Path, file: &SkillFile) -> laravel::Result<()> {
    let path = dir.join(file.path);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, file.contents)?;

    Ok(())
}

#[cfg(unix)]
fn set_mode(dir: &Path, file: &SkillFile) -> laravel::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if file.executable {
        std::fs::set_permissions(dir.join(file.path), std::fs::Permissions::from_mode(0o755))?;
    }

    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_dir: &Path, _file: &SkillFile) -> laravel::Result<()> {
    Ok(())
}

/// Prints the setup each registered bot still needs: whether a value is set, never the value.
fn next_steps(console: &mut Console, routers: &Routers) {
    let config = laravel::config();

    for bot in &config.section::<TelegramConfig>().bots {
        let prefix = env_prefix(&bot.name);

        if bot.token().is_none() {
            console.line(format!("Create a bot with @BotFather and set {prefix}TOKEN in .env."));
        }

        if bot.webhook_secret().is_none() {
            console.line(format!("Set {prefix}WEBHOOK_SECRET in .env before using a webhook."));
        }

        if routers.0.get(&bot.name).is_some_and(|routes| routes.is_empty()) {
            console.line(match bot.name.as_str() {
                "default" => "Declare the bot's handlers in src/routes/telegram.rs.".to_owned(),
                name => format!("Declare the `{name}` bot's handlers in the routes function it is registered with."),
            });
        }
    }

    console.line(
        "Run it with `laravel telegram:run`, or set a webhook with `laravel telegram:webhook:set` and the menu with `laravel telegram:commands:sync`.",
    );
}
