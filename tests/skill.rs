mod common;
#[path = "skill/sketches.rs"]
mod sketches;

use std::path::Path;
use std::process::Command;

use common::configure;
use sketches::{Counter, CounterAction, Signup};
use telegram_laravel::TelegramServiceProvider;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::prelude::*;
use telegram_laravel::testing::__skill_files;
use telegram_laravel::testing::prelude::*;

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

#[test]
fn skill_frontmatter_is_valid_yaml() {
    let frontmatter = skill_md()
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map(|(frontmatter, _)| frontmatter)
        .expect("SKILL.md starts with a frontmatter block");

    for line in frontmatter.lines() {
        let (key, value) = line
            .split_once(": ")
            .unwrap_or_else(|| panic!("not a `key: value` line: {line}"));
        let quoted = value.len() > 1 && value.starts_with('"') && value.ends_with('"');

        assert!(["name", "description"].contains(&key), "unexpected key `{key}`");
        if quoted {
            assert!(
                !value[1..value.len() - 1].contains(['"', '\\']),
                "`{key}` has a character to escape"
            );
        } else {
            assert!(
                !value.contains(": ") && !value.contains(" #") && !value.starts_with('"'),
                "`{key}` needs double quotes to be valid YAML: {value}"
            );
        }
    }
}

/// Every API the skill names. Each one is used in `apis_named_in_the_skill` below, so renaming it
/// fails to compile.
const APIS: &[&str] = &[
    "use telegram_laravel::prelude::*;",
    "TelegramServiceProvider::routes",
    "pub fn routes(bot: &mut Bot)",
    "bot.middleware(",
    "bot.command(",
    "bot.message(",
    "bot.fallback(",
    ".when(",
    ".description(",
    "ctx.reply(",
    "`ctx.set` / `ctx.get`",
    "laravel::config().section::<T>()",
    "ctx.from()",
    "ctx.text()",
    "ctx.message()",
    "`CallbackData::PREFIX`",
    "Button::data",
    "bot.callback_data(handler)",
    "ctx.edit(text)",
    "Keyboard::new().row([",
    "ctx.reply(..).keyboard(keyboard)",
    "async fn(ctx: Context, next: Next) -> laravel::Result<()>",
    "next.run(ctx).await",
    "ctx.set(value)",
    "ctx.get::<T>()?",
    "View::new(",
    "action(\"+1\", CounterAction::Add)",
    "`MenuFlow::Stay`",
    "`MenuFlow::Close`",
    "`Conversation::ended`",
    "`Option<FileRef>`",
    "`Menu::render`",
    "`Menu::tap`",
    "bot.menu::<M>()",
    "open::<M>",
    "ctx.open(value)",
    "`Conversation::start`",
    "`Conversation::handle`",
    "`Flow::Wait`",
    "`Flow::End`",
    "`Flow::Pass`",
    "`Conversation::CAPTURES_EVERYTHING`",
    "bot.conversation::<C>()",
    "start::<C>",
    "ctx.start(value)",
    "Inject<Telegram>",
    "telegram.bot(\"admin\")",
    "telegram_laravel::api::AsyncTelegramApi",
    "`TelegramError` trait (in the prelude)",
    "is_blocked()",
    "is_unreachable()",
    "is_rate_limited()",
    "retry_after()",
    "`Payload::PREFIX`",
    "ctx.invoice(title, description, &payload, stars)",
    "bot.pre_checkout(check)",
    "Err(decline(\"Sold out\"))",
    "bot.paid(deliver)",
    "ctx.payment()?.telegram_payment_charge_id",
    "ctx.file()",
    "ctx.download(&file.id)",
    "ctx.reply_photo(file)",
    "`.caption(..)`, `.html()`, `.keyboard(..)` and `.silent()`",
    "ReplyKeyboard::new().row([",
    "bot.text(\"⚙️ Settings\", handler)",
    "ReplyKeyboard::remove()",
    "bot.membership(handler)",
    "`Membership::Blocked`",
    "bot.inline_query(handler)",
    "ctx.inline_query()",
    "ctx.answer_inline(results)",
    "InlineResult::article(",
    ".cache_time(",
    ".membership(Membership::Blocked)",
    ".inline_query(\"cats\")",
    "assert_answered_inline(|p| ..)",
    "assert_not_answered_inline()",
    "use telegram_laravel::testing::prelude::*;",
    "app.swap(Telegram::fake())",
    "app.telegram()",
    ".text(\"/start\")",
    ".tap(value)",
    ".callback(\"raw\")",
    ".pre_checkout(payload, stars)",
    ".successful_payment(payload, stars)",
    ".update(json!(",
    ".from(42)",
    ".chat(-100)",
    ".bot(\"admin\")",
    ".allow_errors()",
    "app.telegram().conversation::<C>()",
    "app.telegram().menu::<M>()",
    "assert_sent(method, check)",
    "assert_sent_times",
    "assert_not_sent",
    "assert_nothing_sent",
    "assert_approved",
    "assert_declined",
    "telegram.fail(",
    "telegram.file(id, bytes)",
    "app.travel(61.minutes())",
];

#[expect(dead_code, reason = "it only has to compile")]
async fn apis_named_in_the_skill<T, M, C, P>(
    bot: &mut Bot,
    ctx: Context,
    telegram: Inject<Telegram>,
    payload: P,
    app: Application,
) -> laravel::Result<()>
where
    T: CallbackData + Default,
    M: Menu + Default,
    C: Conversation + Default,
    P: Payload + Clone,
{
    async fn handler(_ctx: Context) -> laravel::Result<()> {
        Err(decline("Sold out"))
    }

    async fn typed<V>(_ctx: Context, _value: V) -> laravel::Result<()> {
        Err(decline("Sold out"))
    }

    async fn membership(_ctx: Context, _change: Membership) -> laravel::Result<()> {
        Ok(())
    }

    async fn middleware(ctx: Context, next: Next) -> laravel::Result<()> {
        next.run(ctx).await
    }

    let _ = telegram_laravel::TelegramServiceProvider::routes(|bot: &mut Bot| {
        bot.middleware(middleware);
        bot.command("start", handler).description("Start the bot");
        bot.message(handler).when(|ctx| ctx.text().is_some());
        bot.fallback(handler).when(|ctx| ctx.message().is_some());
    });
    bot.callback_data(typed::<T>);
    bot.menu::<M>();
    bot.command("settings", open::<M>);
    bot.conversation::<C>();
    bot.command("signup", start::<C>);
    bot.pre_checkout(typed::<P>);
    bot.paid(typed::<P>);
    bot.text("⚙️ Settings", handler);
    bot.membership(membership);
    bot.inline_query(handler);

    let _ = (T::PREFIX, P::PREFIX, C::CAPTURES_EVERYTHING);
    let _ = (M::render, M::tap, C::start, C::handle);
    let _ = [Flow::Wait, Flow::End, Flow::Pass];
    let _ = [MenuFlow::Stay, MenuFlow::Close];
    let _ = C::ended;
    let _: View<T> = View::new("Pick one").row([action("Yes", T::default())]);
    let keyboard = Keyboard::new().row([Button::data("Yes", T::default())]);
    ctx.reply("Ship it?").keyboard(keyboard).await?;

    ctx.from()?;
    ctx.set(42_u32);
    ctx.get::<u32>()?;
    let _ = laravel::config().section::<telegram_laravel::TelegramConfig>();
    ctx.edit("Thanks").await?;
    ctx.open(M::default()).await?;
    ctx.start(C::default()).await?;
    ctx.invoice("Pro", "30 days of Pro", &payload, 250).await?;
    ctx.reply_photo("https://example.com/cat.jpg")
        .caption("A cat")
        .html()
        .silent()
        .await?;
    let keyboard = ReplyKeyboard::new().row(["⚙️ Settings", "❓ Help"]).resize();
    ctx.reply("What next?").keyboard(keyboard).await?;
    ctx.reply("Done").keyboard(ReplyKeyboard::remove()).await?;
    let _ = Membership::Blocked;
    let query = ctx.inline_query().unwrap_or_default();
    let result = InlineResult::article("1", query, query);
    ctx.answer_inline([result]).cache_time(60).personal().await?;
    let _ = &ctx.payment()?.telegram_payment_charge_id;
    let file: Option<telegram_laravel::FileRef> = ctx.file();
    if let Some(file) = file {
        ctx.download(&file.id).await?;
    }
    if let Err(error) = ctx.reply("Hi").await
        && (error.is_blocked() || error.is_unreachable() || error.is_rate_limited())
    {
        error.retry_after();
        let _ = telegram.bot("admin").get_me().await;
    }

    let fake = app.swap(Telegram::fake());
    fake.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");
    fake.file("photo-1", b"hello".to_vec());
    app.telegram().text("/start").from(42).chat(-100).bot("admin").await;
    app.telegram().tap(T::default()).await;
    app.telegram().callback("raw").await;
    app.telegram().pre_checkout(payload.clone(), 250).await;
    app.telegram().successful_payment(payload, 250).await;
    app.telegram().membership(Membership::Blocked).await;
    app.telegram().inline_query("cats").await;
    app.telegram().update(json!({})).allow_errors().await;
    app.telegram().conversation::<C>().await;
    app.telegram().menu::<M>().await;
    app.travel(61.minutes());
    fake.assert_sent("sendMessage", |p| p["text"] == "Hi");
    fake.assert_sent_times("sendMessage", 1);
    fake.assert_not_sent("sendPhoto");
    fake.assert_nothing_sent();
    fake.assert_approved();
    fake.assert_declined("Sold out");
    fake.assert_answered_inline(|p| p["results"][0]["title"] == "Cats");
    fake.assert_not_answered_inline();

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
    let console: String = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/console"))
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();

    for command in [
        "telegram:install",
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
    let missing = ["python3", "rustc"].into_iter().find(|program| {
        !Command::new("sh")
            .args(["-c", &format!("command -v {program}")])
            .output()
            .is_ok_and(|output| output.status.success())
    });
    if let Some(program) = missing {
        eprintln!("skipped: sh or {program} is missing");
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

fn sketch_routes(bot: &mut Bot) {
    bot.menu::<Counter>();
    bot.conversation::<Signup>();

    bot.command("counter", open::<Counter>);
    bot.command("signup", start::<Signup>);
    bot.command("ask", sketches::ask);
    bot.callback_data(sketches::vote);
}

fn sketching() -> Application {
    configure(TelegramServiceProvider::routes(sketch_routes)).create()
}

/// The skill's code blocks with the given marker, one per line with indentation dropped.
fn sketches_marked(marker: &str) -> Vec<String> {
    skill_md()
        .split("```rust\n")
        .skip(1)
        .filter_map(|rest| rest.split_once("```").map(|(block, _)| block))
        .filter(|block| block.contains(marker))
        .map(unindent)
        .collect()
}

fn unindent(code: &str) -> String {
    code.lines().map(str::trim).collect::<Vec<_>>().join("\n")
}

#[test]
fn skill_sketches_are_the_compiled_ones() {
    let compiled = unindent(include_str!("skill/sketches.rs"));

    for marker in [
        "impl Menu for",
        "impl Conversation for",
        "let keyboard = Keyboard::new()",
    ] {
        let sketches = sketches_marked(marker);

        assert_eq!(sketches.len(), 1, "SKILL.md has one sketch with `{marker}`");
        assert!(
            compiled.contains(&sketches[0]),
            "tests/skill/sketches.rs doesn't match SKILL.md's sketch with `{marker}`"
        );
    }
}

#[laravel::test(app = sketching)]
async fn menu_sketch_counts_taps(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/counter").await;
    app.telegram().tap(CounterAction::Add).await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Count: 0");
    telegram.assert_sent("editMessageText", |p| p["text"] == "Count: 1");
}

#[laravel::test(app = sketching)]
async fn conversation_sketch_asks_twice(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Ada").await;
    app.telegram().text("ada@example.com").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "What's your name?");
    telegram.assert_sent("sendMessage", |p| p["text"] == "And your email?");
    telegram.assert_sent("sendMessage", |p| p["text"] == "Thanks, Ada!");
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}

#[laravel::test(app = sketching)]
async fn buttons_sketch_sends_a_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/ask").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"] == "Ship it?"
            && p["reply_markup"]["inline_keyboard"][0]
                .as_array()
                .is_some_and(|row| row.len() == 2)
    });
}

#[laravel::test(app = sketching)]
async fn buttons_sketch_receives_the_vote(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/ask").await;
    app.telegram().tap(sketches::Vote::No).await;

    telegram.assert_sent("editMessageText", |p| p["text"] == "Holding it.");
}
