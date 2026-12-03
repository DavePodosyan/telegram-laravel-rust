mod common;

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::configure;
use laravel::cache;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, TelegramConfig, TelegramServiceProvider};

/// How many times a handler ran.
#[derive(Default)]
struct Runs(AtomicUsize);

impl Runs {
    async fn count() -> laravel::Result<()> {
        laravel::resolve::<Runs>().await?.0.fetch_add(1, Ordering::Relaxed);

        Ok(())
    }

    async fn total(app: &Application) -> usize {
        app.resolve::<Runs>().await.0.load(Ordering::Relaxed)
    }
}

async fn ping(ctx: Context) -> laravel::Result<()> {
    Runs::count().await?;
    ctx.reply("pong").await?;

    Ok(())
}

async fn fail(_ctx: Context) -> laravel::Result<()> {
    Runs::count().await?;

    Err(laravel::abort_with(500, "the handler broke"))
}

fn routes(bot: &mut Bot) {
    bot.command("ping", ping);
    bot.command("fail", fail);
}

fn build(envs: &[(&str, &str)]) -> Application {
    configure(TelegramServiceProvider::routes(routes).bot("admin", routes))
        .with_envs(envs.iter().copied())
        .with_services(|app| {
            app.instance(Runs::default());
        })
        .create()
}

fn app() -> Application {
    build(&[])
}

fn undeduped() -> Application {
    build(&[("TELEGRAM_DEDUPE", "false")])
}

fn cache_down() -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_config(|config, _| {
            config
                .cache
                .add_store("down", laravel::config::cache::StoreConfig::custom("down"));
            config.cache.default = "down".into();
        })
        .with_services(|app| {
            app.instance(Runs::default());
            app.cache().extend("down", |_, _| async { Ok(Down) });
        })
        .create()
}

#[laravel::test(app = app)]
async fn same_update_twice_runs_once(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().update_id(500).text("/ping").await.assert_ok();
    app.telegram().update_id(500).text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 1);
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn different_updates_both_run(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().update_id(501).text("/ping").await.assert_ok();
    app.telegram().update_id(502).text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 2);
    telegram.assert_sent_times("sendMessage", 2);
}

#[laravel::test(app = app)]
async fn bots_dedupe_their_own_updates(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().update_id(503).text("/ping").await.assert_ok();
    app.telegram()
        .bot("admin")
        .update_id(503)
        .text("/ping")
        .await
        .assert_ok();

    assert_eq!(Runs::total(&app).await, 2);
}

#[laravel::test(app = app)]
async fn in_flight_copy_retries_and_resend_after_retry_is_handled(app: Application) -> laravel::Result<()> {
    let telegram = app.swap(Telegram::fake());
    let key = "telegram:default:update:600";
    cache::put(key, "running", Duration::from_secs(60)).await?;

    app.telegram()
        .update_id(600)
        .text("/ping")
        .allow_errors()
        .await
        .assert_status(503);

    assert_eq!(cache::get::<String>(key).await?.as_deref(), Some("running"));
    assert_eq!(Runs::total(&app).await, 0);

    cache::forget(key).await?;
    app.telegram().update_id(600).text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 1);
    telegram.assert_sent_times("sendMessage", 1);
    assert_eq!(cache::get::<String>(key).await?.as_deref(), Some("done"));

    Ok(())
}

#[laravel::test(app = app)]
async fn failed_handler_is_not_rerun(app: Application) {
    app.swap(Telegram::fake());

    app.telegram()
        .update_id(700)
        .text("/fail")
        .allow_errors()
        .await
        .assert_ok();
    app.telegram()
        .update_id(700)
        .text("/fail")
        .allow_errors()
        .await
        .assert_ok();

    assert_eq!(Runs::total(&app).await, 1);
}

#[laravel::test(app = undeduped)]
async fn dedupe_off_runs_twice(app: Application) -> laravel::Result<()> {
    let telegram = app.swap(Telegram::fake());

    app.telegram().update_id(800).text("/ping").await.assert_ok();
    app.telegram().update_id(800).text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 2);
    telegram.assert_sent_times("sendMessage", 2);
    assert_eq!(cache::get::<String>("telegram:default:update:800").await?, None);

    Ok(())
}

#[laravel::test(app = cache_down)]
async fn cache_failure_still_handles_the_update(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    app.telegram().update_id(900).text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 1);
    telegram.assert_sent_times("sendMessage", 1);
    let logs = logs.text();
    assert!(logs.contains("WARN"), "{logs}");
    assert!(logs.contains("checking for a duplicate Telegram update"), "{logs}");
}

#[laravel::test(app = app)]
async fn polling_skips_a_redelivered_update(app: Application) {
    let telegram = app.swap(Telegram::fake());

    assert_eq!(app.telegram().update_id(42).text("/ping").enqueue().await, 42);
    app.telegram().update_id(42).text("/ping").enqueue().await;

    app.command("telegram:run --once").await.assert_successful();

    assert_eq!(Runs::total(&app).await, 1);
    telegram.assert_sent_times("sendMessage", 1);
}

async fn booted(envs: &[(&str, &str)]) -> Application {
    let app = build(envs);
    app.boot().await.expect("the application should boot");
    app
}

fn dedupe(app: &Application, bot: &str) -> bool {
    app.config().section::<TelegramConfig>().bot(bot).unwrap().dedupe
}

#[laravel::test]
async fn dedupe_is_on_by_default() {
    let app = booted(&[]).await;

    assert!(dedupe(&app, "default"));
    assert!(dedupe(&app, "admin"));
}

#[laravel::test]
async fn dedupe_is_turned_off_per_bot() {
    let app = booted(&[("TELEGRAM_DEDUPE", "false")]).await;

    assert!(!dedupe(&app, "default"));
    assert!(dedupe(&app, "admin"));

    let app = booted(&[("TELEGRAM_ADMIN_DEDUPE", "off")]).await;

    assert!(dedupe(&app, "default"));
    assert!(!dedupe(&app, "admin"));
}

/// A cache store where everything fails.
struct Down;

fn down<T>() -> laravel::Result<T> {
    Err(laravel::Error::msg("the cache is down"))
}

impl cache::Store for Down {
    async fn get(&self, _: &str) -> laravel::Result<Option<String>> {
        down()
    }

    async fn put(&self, _: &str, _: String, _: Duration) -> laravel::Result<()> {
        down()
    }

    async fn add(&self, _: &str, _: String, _: Duration) -> laravel::Result<bool> {
        down()
    }

    async fn increment(&self, _: &str, _: i64) -> laravel::Result<Option<i64>> {
        down()
    }

    async fn forget(&self, _: &str) -> laravel::Result<bool> {
        down()
    }

    async fn flush(&self) -> laravel::Result<()> {
        down()
    }

    async fn acquire_lock(&self, _: &str, _: &str, _: Duration) -> laravel::Result<bool> {
        down()
    }

    async fn release_lock(&self, _: &str, _: &str) -> laravel::Result<bool> {
        down()
    }
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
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
async fn posted_and_queued_updates_both_run(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/ping").await.assert_ok();
    app.telegram().text("/ping").enqueue().await;
    app.command("telegram:run --once").await.assert_successful();
    app.telegram().text("/ping").await.assert_ok();

    assert_eq!(Runs::total(&app).await, 3);
    telegram.assert_sent_times("sendMessage", 3);
}
