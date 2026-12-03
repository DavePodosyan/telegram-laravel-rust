mod common;

use common::configure;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, TelegramServiceProvider};

const TOKEN: &str = "123456789:AAHdistinctiveTokenNeedle_xyz0123456789";
const ADMIN_TOKEN: &str = "987654321:AAHadminTokenNeedle_abcdefghijklmnopqrs";
const SECRET: &str = "distinctive-webhook-secret-needle";

fn noop(_: &mut Bot) {}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(noop))
        .with_env("APP_URL", "https://bot.example.com")
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .create()
}

fn two_bots() -> Application {
    configure(TelegramServiceProvider::routes(noop).bot("admin", noop))
        .with_env("APP_URL", "https://bot.example.com")
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_ADMIN_TOKEN", ADMIN_TOKEN)
        .create()
}

fn without_a_secret() -> Application {
    configure(TelegramServiceProvider::routes(noop))
        .with_env("APP_ENV", "production")
        .with_env("APP_URL", "https://bot.example.com")
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .create()
}

fn without_a_token() -> Application {
    configure(TelegramServiceProvider::routes(noop))
        .with_env("APP_URL", "https://bot.example.com")
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .create()
}

fn plain_http() -> Application {
    configure(TelegramServiceProvider::routes(noop))
        .with_env("APP_URL", "http://localhost:8000")
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .create()
}

#[laravel::test(app = app)]
async fn set_uses_app_url_and_secret(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set")
        .await
        .assert_successful()
        .assert_error_output_contains("https://bot.example.com/api/telegram/default/webhook");

    telegram.assert_sent("setWebhook", |p| {
        p["url"] == "https://bot.example.com/api/telegram/default/webhook" && p["secret_token"] == SECRET
    });
    telegram.assert_sent("setWebhook", |p| {
        p.get("drop_pending_updates").is_none()
            && p.get("max_connections").is_none()
            && p.get("allowed_updates").is_none()
    });
}

#[laravel::test(app = app)]
async fn set_accepts_a_url(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set --url=https://tunnel.example.net/hook")
        .await
        .assert_successful()
        .assert_error_output_contains("https://tunnel.example.net/hook");

    telegram.assert_sent("setWebhook", |p| p["url"] == "https://tunnel.example.net/hook");
}

#[laravel::test(app = without_a_secret)]
async fn set_refuses_without_a_secret(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("TELEGRAM_WEBHOOK_SECRET");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = plain_http)]
async fn set_refuses_http_urls(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("https://")
        .assert_error_output_contains("--url");

    app.command("telegram:webhook:set --url=http://tunnel.example.net/hook")
        .await
        .assert_exit_code(1);

    telegram.assert_nothing_sent();
}

#[laravel::test(app = without_a_token)]
async fn set_refuses_without_a_token(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("TELEGRAM_TOKEN");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn set_passes_options(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set --drop-pending --allowed-updates=message,callback_query --max-connections=5")
        .await
        .assert_successful();

    telegram.assert_sent("setWebhook", |p| {
        p["drop_pending_updates"] == true
            && p["allowed_updates"] == json!(["message", "callback_query"])
            && p["max_connections"] == 5
    });
}

#[laravel::test(app = app)]
async fn set_rejects_unknown_update_types(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set --allowed-updates=messages")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`messages` isn't a Telegram update type");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn set_reports_telegram_errors(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("setWebhook", 400, "Bad Request: bad webhook: Failed to resolve host");

    app.command("telegram:webhook:set")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Failed to resolve host");
}

#[laravel::test(app = app)]
async fn info_prints_status(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond(
        "getWebhookInfo",
        json!({
            "url": "https://bot.example.com/api/telegram/default/webhook",
            "has_custom_certificate": false,
            "pending_update_count": 7,
            "last_error_date": 1_764_720_000,
            "last_error_message": "Connection timed out",
            "max_connections": 40,
            "allowed_updates": ["message", "callback_query"],
        }),
    );

    app.command("telegram:webhook:info")
        .await
        .assert_successful()
        .assert_output_contains("https://bot.example.com/api/telegram/default/webhook")
        .assert_output_contains("Pending updates: 7")
        .assert_output_contains("Connection timed out")
        .assert_output_contains("2025-12-03T00:00:00Z")
        .assert_output_contains("Max connections: 40")
        .assert_output_contains("message, callback_query")
        .assert_output_contains("Secret configured: yes");
}

#[laravel::test(app = app)]
async fn info_without_webhook_says_polling(app: Application) {
    app.swap(Telegram::fake());

    app.command("telegram:webhook:info")
        .await
        .assert_successful()
        .assert_output_contains("URL: none (polling)")
        .assert_output_contains("Pending updates: 0")
        .assert_output_contains("Last error: none");
}

#[laravel::test(app = without_a_secret)]
async fn info_says_when_no_secret_is_configured(app: Application) {
    app.swap(Telegram::fake());

    app.command("telegram:webhook:info")
        .await
        .assert_successful()
        .assert_output_contains("Secret configured: no");
}

#[laravel::test(app = app)]
async fn remove_deletes_it(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:remove")
        .await
        .assert_successful()
        .assert_error_output_contains("Removed the `default` bot's webhook");

    telegram.assert_sent("deleteWebhook", |p| p.get("drop_pending_updates").is_none());
}

#[laravel::test(app = app)]
async fn remove_can_drop_pending(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:remove --drop-pending")
        .await
        .assert_successful();

    telegram.assert_sent("deleteWebhook", |p| p["drop_pending_updates"] == true);
}

#[laravel::test(app = two_bots)]
async fn all_acts_on_every_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set --all").await.assert_successful();

    telegram.bot("default").assert_sent("setWebhook", |p| {
        p["url"] == "https://bot.example.com/api/telegram/default/webhook"
    });
    telegram.bot("admin").assert_sent("setWebhook", |p| {
        p["url"] == "https://bot.example.com/api/telegram/admin/webhook"
    });

    app.command("telegram:webhook:info --all")
        .await
        .assert_successful()
        .assert_output_contains("Bot: default")
        .assert_output_contains("Bot: admin");
    telegram.assert_sent_times("getWebhookInfo", 2);

    app.command("telegram:webhook:remove --all").await.assert_successful();
    telegram.bot("default").assert_sent_times("deleteWebhook", 1);
    telegram.bot("admin").assert_sent_times("deleteWebhook", 1);
}

#[laravel::test(app = two_bots)]
async fn all_and_a_bot_name_conflict(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:remove admin --all")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("--all");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = two_bots)]
async fn a_named_bot_acts_alone(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:webhook:set admin").await.assert_successful();

    telegram.assert_sent_times("setWebhook", 1);
    telegram.bot("admin").assert_sent_times("setWebhook", 1);
}

#[laravel::test(app = app)]
async fn unknown_bots_list_the_registered_ones(app: Application) {
    let telegram = app.swap(Telegram::fake());

    for command in ["set", "info", "remove"] {
        app.command(&format!("telegram:webhook:{command} nope"))
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("No Telegram bot named `nope` is registered. Registered bots: default.");
    }

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn secrets_never_appear_in_output(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond(
        "getWebhookInfo",
        json!({
            "url": format!("https://bot.example.com/{TOKEN}/hook"),
            "has_custom_certificate": false,
            "pending_update_count": 0,
            "last_error_message": format!("Wrong response from https://bot.example.com/{TOKEN}/hook"),
            "last_error_date": 1_764_720_000,
        }),
    );

    let set = app.command("telegram:webhook:set").await;
    let info = app.command("telegram:webhook:info").await;

    telegram.fail(
        "setWebhook",
        400,
        &format!("Bad Request: bad webhook: {SECRET} {TOKEN}"),
    );
    let failed = app
        .command(&format!(
            "telegram:webhook:set --url=https://bot.example.com/{TOKEN}/hook"
        ))
        .await;
    failed.assert_exit_code(1);

    for output in [set, info, failed] {
        output
            .assert_output_missing(TOKEN)
            .assert_output_missing(SECRET)
            .assert_error_output_missing(TOKEN)
            .assert_error_output_missing(SECRET);
    }
}
