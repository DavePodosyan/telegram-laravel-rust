mod common;

use common::configure;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, TelegramServiceProvider};

async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("welcome").await?;

    Ok(())
}

async fn admin_start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("admin welcome").await?;

    Ok(())
}

async fn greet(ctx: Context) -> laravel::Result<()> {
    let name = ctx.from()?.first_name.clone();
    ctx.reply(format!("hello {name}")).await?;

    Ok(())
}

async fn vote(ctx: Context) -> laravel::Result<()> {
    let data = ctx.callback_data().unwrap_or_default().to_owned();
    ctx.reply(format!("voted {data}")).await?;

    Ok(())
}

async fn boom(_: Context) -> laravel::Result<()> {
    Err(laravel::abort_with(500, "boom"))
}

fn default_routes(bot: &mut Bot) {
    bot.command("start", start);
    bot.command("greet", greet);
    bot.command("boom", boom);
    bot.callback("vote:", vote);
}

fn admin_routes(bot: &mut Bot) {
    bot.command("start", admin_start);
}

fn app() -> Application {
    configure(
        TelegramServiceProvider::new()
            .bot("default", default_routes)
            .bot("admin", admin_routes),
    )
    .create()
}

fn production() -> Application {
    configure(TelegramServiceProvider::routes(default_routes))
        .with_env("APP_ENV", "production")
        .create()
}

#[laravel::test(app = app)]
async fn text_runs_the_command_for_the_default_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await.assert_ok();

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].bot, "default");
    assert_eq!(sent[0].params["text"], "welcome");
}

#[laravel::test(app = app)]
async fn the_default_sender_is_test(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/greet").await.assert_ok();

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent[0].params["text"], "hello Test");
    assert_eq!(sent[0].params["chat_id"], 1001);
}

#[laravel::test(app = app)]
async fn from_and_chat_set_the_sender_and_chat(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().from(5).chat(77).text("/start").await.assert_ok();

    assert_eq!(telegram.sent("sendMessage")[0].params["chat_id"], 77);
}

#[laravel::test(app = app)]
async fn chat_defaults_to_the_sender(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().from(5).text("/start").await.assert_ok();

    assert_eq!(telegram.sent("sendMessage")[0].params["chat_id"], 5);
}

#[laravel::test(app = app)]
async fn callback_runs_the_callback_route(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chat(9).callback("vote:yes").await.assert_ok();

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].params["text"], "voted yes");
    assert_eq!(sent[0].params["chat_id"], 9);
}

#[laravel::test(app = app)]
async fn bot_targets_another_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().bot("admin").text("/start").await.assert_ok();

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent[0].bot, "admin");
    assert_eq!(sent[0].params["text"], "admin welcome");
}

#[laravel::test(app = app)]
#[should_panic(expected = "nope")]
async fn unregistered_bots_panic_naming_the_registered_ones(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().bot("nope").text("/start").await;
}

#[laravel::test(app = app)]
async fn raw_updates_are_sent_as_is(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update(json!({"message": {
            "message_id": 3, "date": 1700000000, "chat": {"id": 3, "type": "private"},
            "text": "/start", "entities": [{"type": "bot_command", "offset": 0, "length": 6}],
        }}))
        .await
        .assert_ok();

    assert_eq!(telegram.sent("sendMessage")[0].params["chat_id"], 3);
}

#[laravel::test(app = app)]
#[should_panic(expected = "The Telegram handler failed: boom")]
async fn handler_errors_panic_with_the_cause(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/boom").await;
}

#[laravel::test(app = app)]
async fn allow_errors_returns_the_response(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/boom").allow_errors().await.assert_ok();
}

#[laravel::test(app = app)]
async fn allow_errors_posts_unreadable_updates_as_is(app: Application) {
    app.swap(Telegram::fake());

    app.telegram()
        .update(json!([1]))
        .allow_errors()
        .await
        .assert_status(400);
    app.telegram()
        .update(json!({"a_future_kind": {}}))
        .allow_errors()
        .await
        .assert_status(200);
}

#[laravel::test(app = app)]
#[should_panic(
    expected = "The simulated update isn't a Telegram update this version of frankenstein understands: missing field `chat`"
)]
async fn unreadable_updates_panic_with_the_reason(app: Application) {
    app.swap(Telegram::fake());

    app.telegram()
        .update(json!({"message": {"message_id": 1, "date": 1700000000, "text": "/start"}}))
        .await;
}

#[laravel::test(app = app)]
#[should_panic(expected = "\"text\": \"/start\"")]
async fn unreadable_update_panics_show_the_update(app: Application) {
    app.swap(Telegram::fake());

    app.telegram()
        .update(json!({"message": {"message_id": 1, "date": 1700000000, "text": "/start"}}))
        .await;
}

#[laravel::test(app = app)]
#[should_panic(
    expected = "app.telegram() needs the fake. Swap it in first: let telegram = app.swap(Telegram::fake());"
)]
async fn simulated_updates_need_the_fake(app: Application) {
    app.telegram().text("/start").await;
}

#[laravel::test(app = app)]
#[should_panic(
    expected = "Call .text(..), .callback(..), .tap(..), .pre_checkout(..), .successful_payment(..), .refunded_payment(..), .membership(..), .inline_query(..), .chosen_inline_result(..) or .update(..) before awaiting."
)]
async fn simulated_updates_need_content(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().await;
}

#[laravel::test(app = production)]
async fn a_bot_without_a_secret_gets_403(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/start").await.assert_status(403);
}

#[laravel::test(app = app)]
async fn group_commands_addressed_to_the_test_username_run(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update(json!({
            "message": {
                "message_id": 1,
                "date": 1_700_000_000,
                "chat": { "id": -100, "type": "supergroup", "title": "Team" },
                "from": { "id": 7, "is_bot": false, "first_name": "Ada" },
                "text": "/start@default_test_bot",
                "entities": [{ "type": "bot_command", "offset": 0, "length": 23 }],
            }
        }))
        .await;

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == -100 && p["text"] == "welcome");
}
