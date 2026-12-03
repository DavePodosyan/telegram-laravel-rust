use std::path::Path;
use std::process::Command;

use telegram_laravel::testing::__skill_files;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, CallbackData, Context, Conversation, Menu, Payload, TelegramError};

fn skill_file(path: &str) -> &'static str {
    __skill_files()
        .iter()
        .find(|(file, _)| *file == path)
        .map(|(_, contents)| *contents)
        .unwrap_or_else(|| panic!("`{path}` isn't embedded"))
}

fn skill_md() -> &'static str {
    skill_file("SKILL.md")
}

#[test]
fn skill_files_are_embedded() {
    let paths: Vec<_> = __skill_files().iter().map(|(path, _)| *path).collect();

    assert_eq!(paths, ["SKILL.md", "scripts/docs-path.sh"]);
    assert!(skill_md().starts_with("---\nname: telegram-laravel\n"));
    assert!(skill_file("scripts/docs-path.sh").starts_with("#!/usr/bin/env sh\n"));
}

/// Every API the skill names. Each one is used in `apis_named_in_the_skill` below, so renaming it
/// fails to compile.
const APIS: &[&str] = &[
    "TelegramServiceProvider::routes",
    "bot.command",
    "ctx.reply",
    "CallbackData",
    "bot.callback_data::<T, _>",
    "ctx.data::<T>()",
    "Menu",
    "bot.menu::<M>()",
    "ctx.open",
    "open::<M>",
    "Conversation",
    "bot.conversation::<C>()",
    "ctx.start",
    "start::<C>",
    "Inject<Telegram>",
    "telegram.bot(",
    "TelegramError",
    "is_unreachable()",
    "Payload",
    "ctx.invoice",
    "bot.pre_checkout::<T, _>",
    "bot.paid::<T, _>",
    "ctx.payment()",
    "decline(",
    "ctx.file()",
    "ctx.download",
    "Telegram::fake()",
    "app.telegram()",
    "assert_sent",
];

#[allow(dead_code)]
async fn apis_named_in_the_skill<T: CallbackData, M: Menu + Default, C: Conversation + Default, P: Payload>(
    bot: &mut Bot,
    ctx: Context,
    telegram: Inject<Telegram>,
    payload: P,
    app: Application,
) -> laravel::Result<()> {
    async fn handler(_ctx: Context) -> laravel::Result<()> {
        Err(telegram_laravel::decline("Sold out"))
    }

    let _ = telegram_laravel::TelegramServiceProvider::routes(|bot| {
        bot.command("start", handler);
    });
    bot.callback_data::<T, _>(handler);
    bot.menu::<M>();
    bot.command("settings", telegram_laravel::open::<M>);
    bot.conversation::<C>();
    bot.command("signup", telegram_laravel::start::<C>);
    bot.pre_checkout::<P, _>(handler);
    bot.paid::<P, _>(handler);

    ctx.data::<T>()?;
    ctx.open(M::default()).await?;
    ctx.start(C::default()).await?;
    ctx.invoice("Pro", "30 days of Pro", &payload, 250).await?;
    ctx.payment()?;
    if let Some(file) = ctx.file() {
        ctx.download(&file.id).await?;
    }
    if let Err(error) = ctx.reply("Hi").await
        && error.is_unreachable()
    {
        telegram.bot("admin").username().await?;
    }

    let fake = app.swap(Telegram::fake());
    app.telegram().text("/start").await;
    fake.assert_sent("sendMessage", |p| p["text"] == "Hi");

    Ok(())
}

#[test]
fn skill_mentions_only_real_apis() {
    for api in APIS {
        assert!(skill_md().contains(api), "SKILL.md doesn't mention `{api}`");
    }
}

#[test]
fn skill_names_only_real_commands() {
    let console = ["run.rs", "webhook.rs", "commands.rs"]
        .map(|file| {
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/console").join(file)).unwrap()
        })
        .concat();

    for command in [
        "telegram:run",
        "telegram:webhook:set",
        "telegram:webhook:info",
        "telegram:webhook:remove",
        "telegram:commands:sync",
    ] {
        assert!(skill_md().contains(command), "SKILL.md doesn't mention `{command}`");
        assert!(
            console.contains(&format!("#[command(\"{command}\"")),
            "`{command}` isn't a command"
        );
    }
    assert!(skill_md().contains("telegram:install --force"));
}

#[test]
fn skill_links_every_doc() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");

    for entry in std::fs::read_dir(docs).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();

        if name.ends_with(".md") {
            assert!(
                skill_md().contains(&format!("`{name}`")),
                "SKILL.md doesn't link `{name}`"
            );
        }
    }
}

#[test]
fn docs_path_script_finds_the_docs() {
    let available = |program: &str| {
        Command::new("sh")
            .args(["-c", &format!("command -v {program}")])
            .output()
    };
    if !available("python3").is_ok_and(|output| output.status.success()) {
        eprintln!("skipped: sh or python3 is missing");
        return;
    }

    let output = Command::new("sh")
        .arg("skill/scripts/docs-path.sh")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let docs = String::from_utf8(output.stdout).unwrap();
    assert!(Path::new(docs.trim()).join("installation.md").is_file(), "{docs}");
}
