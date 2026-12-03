mod common;

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::configure;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use telegram_laravel::{Bot, Context, Telegram, TelegramServiceProvider};

const SECRET: &str = "telegram-laravel-testing-secret";

static PINGS: AtomicUsize = AtomicUsize::new(0);

async fn ping(_: Context) -> laravel::Result<()> {
    PINGS.fetch_add(1, Ordering::SeqCst);

    Ok(())
}

async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("welcome").await?;

    Ok(())
}

async fn admin_start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("admin welcome").await?;

    Ok(())
}

async fn failing(_: Context) -> laravel::Result<()> {
    Err(laravel::abort_with(500, "the handler broke"))
}

async fn panicking(_: Context) -> laravel::Result<()> {
    panic!("boom");
}

fn default_routes(bot: &mut Bot) {
    bot.command("panic", panicking);
    bot.command("start", start);
    bot.command("fail", failing);
    bot.command("ping", ping);
}

fn admin_routes(bot: &mut Bot) {
    bot.command("start", admin_start);
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(default_routes)).create()
}

fn two_bots() -> Application {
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

fn text(text: &str) -> Value {
    json!({"update_id": 1, "message": {
        "message_id": 1, "date": 0, "chat": {"id": 42, "type": "private"},
        "from": {"id": 7, "is_bot": false, "first_name": "Ada"}, "text": text,
    }})
}

async fn post(app: &Application, bot: &str, update: Value) -> laravel::testing::TestResponse {
    app.post(format!("/api/telegram/{bot}/webhook"))
        .header("x-telegram-bot-api-secret-token", SECRET)
        .json(update)
        .await
}

#[laravel::test(app = app)]
async fn unknown_bots_get_404(app: Application) {
    app.swap(Telegram::fake());

    post(&app, "nope", text("/start")).await.assert_status(404);
}

#[laravel::test(app = app)]
async fn wrong_or_missing_secret_gets_403(app: Application) {
    app.swap(Telegram::fake());

    app.post("/api/telegram/default/webhook")
        .json(text("/start"))
        .await
        .assert_status(403);
    app.post("/api/telegram/default/webhook")
        .header("x-telegram-bot-api-secret-token", "wrong")
        .json(text("/start"))
        .await
        .assert_status(403);
}

#[laravel::test(app = production)]
async fn no_configured_secret_gets_403(app: Application) {
    app.post("/api/telegram/default/webhook")
        .header("x-telegram-bot-api-secret-token", "")
        .json(text("/start"))
        .await
        .assert_status(403);
    app.post("/api/telegram/default/webhook")
        .header("x-telegram-bot-api-secret-token", "anything")
        .json(text("/start"))
        .await
        .assert_status(403);
}

#[laravel::test(app = app)]
async fn non_update_bodies_get_400(app: Application) {
    app.swap(Telegram::fake());

    post(&app, "default", json!([1])).await.assert_status(400);
    post(&app, "default", json!({"x": 1})).await.assert_status(400);
}

#[laravel::test(app = app)]
async fn unknown_update_kinds_get_200(app: Application) {
    app.swap(Telegram::fake());

    post(&app, "default", json!({"update_id": 5, "a_future_kind": {"x": 1}}))
        .await
        .assert_status(200);
}

#[laravel::test(app = app)]
async fn matching_updates_run_the_handler(app: Application) {
    let telegram = app.swap(Telegram::fake());

    post(&app, "default", text("/start")).await.assert_status(200);

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].params["text"], "welcome");
}

#[laravel::test(app = app)]
async fn unmatched_updates_get_200(app: Application) {
    let telegram = app.swap(Telegram::fake());

    post(&app, "default", text("just chatting")).await.assert_status(200);

    assert!(telegram.sent("sendMessage").is_empty());
}

#[laravel::test(app = two_bots)]
async fn routes_are_per_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    post(&app, "admin", text("/start")).await.assert_status(200);

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].bot, "admin");
    assert_eq!(sent[0].params["text"], "admin welcome");
}

#[laravel::test(app = app)]
async fn handler_errors_return_500_with_the_error_under_the_fake(app: Application) {
    app.swap(Telegram::fake());

    let response = post(&app, "default", text("/fail")).await;

    response.assert_status(500);
    response.assert_header("x-telegram-laravel-error", "1");
    response.assert_see("the handler broke");
}

#[laravel::test(app = app)]
async fn allow_errors_header_gives_production_behavior(app: Application) {
    app.swap(Telegram::fake());

    let response = app
        .post("/api/telegram/default/webhook")
        .header("x-telegram-bot-api-secret-token", SECRET)
        .header("x-telegram-laravel-allow-errors", "1")
        .json(text("/fail"))
        .await;

    response.assert_status(200);
}

#[laravel::test(app = app)]
async fn production_handler_errors_return_200(app: Application) {
    post(&app, "default", text("/fail")).await.assert_status(200);
}

#[laravel::test(app = app)]
async fn addressed_command_with_failing_get_me_is_ignored(app: Application) {
    let before = PINGS.load(Ordering::SeqCst);

    post(&app, "default", text("/ping@x")).await.assert_status(200);
    assert_eq!(PINGS.load(Ordering::SeqCst), before);

    let mut ping = text("/ping");
    ping["update_id"] = 2.into();
    post(&app, "default", ping).await.assert_status(200);
    assert_eq!(PINGS.load(Ordering::SeqCst), before + 1);
}

#[laravel::test(app = app)]
async fn production_handler_panics_return_200(app: Application) {
    post(&app, "default", text("/panic")).await.assert_status(200);
}

#[laravel::test(app = app)]
async fn handler_panics_return_500_with_the_message_under_the_fake(app: Application) {
    app.swap(Telegram::fake());

    let response = post(&app, "default", text("/panic")).await;

    response.assert_status(500);
    response.assert_header("x-telegram-laravel-error", "1");
    response.assert_see("Telegram handler panicked: boom");
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn unreadable_updates_log_the_reason(app: Application) {
    app.swap(Telegram::fake());
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    post(&app, "default", json!({"update_id": 5, "a_future_kind": {"x": 1}}))
        .await
        .assert_status(200);

    let logs = logs.text();
    assert!(logs.contains("Ignoring a Telegram update"), "{logs}");
    assert!(logs.contains("update_id=5"), "{logs}");
    assert!(logs.contains("error=no variant of enum UpdateContent"), "{logs}");
}
