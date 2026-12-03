mod common;
#[path = "common/outage.rs"]
mod outage;

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::configure;
use laravel::cache;
use outage::Outage;
use telegram_laravel::testing::prelude::*;

use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::{EditMessageTextParams, SendMessageParams, SendPhotoParams};
use telegram_laravel::api::types::ChatId;
use telegram_laravel::{Bot, Client, Context, TelegramServiceProvider};

static BURST: Mutex<Vec<Option<u64>>> = Mutex::new(Vec::new());

async fn burst(ctx: Context) -> laravel::Result<()> {
    for _ in 0..8 {
        let result = send(ctx.api(), ctx.chat_id().unwrap()).await;

        BURST
            .lock()
            .unwrap()
            .push(result.err().map(|error| api_error(&error).error_code));
    }

    Ok(())
}

fn routes(bot: &mut Bot) {
    bot.command("burst", burst);
}

fn build(envs: &[(&str, &str)]) -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_envs(envs.iter().copied())
        .create()
}

fn app() -> Application {
    build(&[])
}

fn short_budget() -> Application {
    build(&[("TELEGRAM_MAX_WAIT", "1")])
}

fn shared_budget() -> Application {
    build(&[("TELEGRAM_MAX_WAIT", "3")])
}

fn unpaced() -> Application {
    build(&[("TELEGRAM_PACING", "false")])
}

fn cache_down() -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_config(|config, _| {
            config
                .cache
                .add_store("outage", laravel::config::cache::StoreConfig::custom("outage"));
            config.cache.default = "outage".into();
        })
        .with_services(|app| {
            app.cache().extend("outage", |_, _| async {
                Ok(Outage {
                    locks_work: true,
                    memory: cache::MemoryStore::default(),
                })
            });
        })
        .create()
}

async fn send(client: &Client, chat: impl Into<ChatId>) -> Result<(), telegram_laravel::api::Error> {
    let params = SendMessageParams::builder().chat_id(chat).text("hi").build();

    client.send_message(&params).await.map(|_| ())
}

fn api_error(error: &telegram_laravel::api::Error) -> &telegram_laravel::api::response::ErrorResponse {
    match error {
        telegram_laravel::api::Error::Api(response) => response,
        error => panic!("expected an API error, got {error:?}"),
    }
}

fn retry_after(error: &telegram_laravel::api::Error) -> u16 {
    api_error(error)
        .parameters
        .and_then(|parameters| parameters.retry_after)
        .expect("the 429 carries retry_after")
}

fn total(waits: &[Duration]) -> Duration {
    waits.iter().sum()
}

#[laravel::test(app = app)]
async fn private_chats_burst_then_pace(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for _ in 0..3 {
        send(&telegram, 1).await.unwrap();
    }
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    send(&telegram, 1).await.unwrap();

    let waits = telegram.waits();
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert!(
        waits[0] > Duration::from_millis(900) && waits[0] <= Duration::from_secs(1),
        "{waits:?}"
    );
    telegram.assert_sent_times("sendMessage", 4);
}

#[laravel::test(app = app)]
async fn edits_and_chat_actions_dont_count_per_chat(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for message_id in 0..10 {
        let params = EditMessageTextParams::builder()
            .chat_id(1)
            .message_id(message_id)
            .text("edited")
            .build();

        telegram.edit_message_text(&params).await.unwrap();
    }

    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
}

#[laravel::test(app = app)]
async fn groups_allow_twenty_a_minute(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for _ in 0..20 {
        send(&telegram, -100).await.unwrap();
    }
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    send(&telegram, -100).await.unwrap();

    telegram.assert_waited(Duration::from_millis(2_900));
}

#[laravel::test(app = app)]
async fn overall_limit_is_thirty_a_second(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for chat in 1..=30 {
        send(&telegram, chat).await.unwrap();
    }
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    send(&telegram, 31).await.unwrap();

    let waits = telegram.waits();
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert!(
        waits[0] > Duration::ZERO && waits[0] <= Duration::from_millis(34),
        "{waits:?}"
    );
}

#[laravel::test(app = app)]
async fn channel_usernames_count_as_groups(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for _ in 0..20 {
        send(&telegram, "@news".to_owned()).await.unwrap();
    }
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    send(&telegram, "@news".to_owned()).await.unwrap();

    telegram.assert_waited(Duration::from_millis(2_900));
}

#[laravel::test(app = short_budget)]
async fn over_budget_returns_a_429(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for _ in 0..5 {
        send(&telegram, 1).await.unwrap();
    }
    assert!(
        telegram.waits().iter().all(|wait| *wait <= Duration::from_secs(1)),
        "{:?}",
        telegram.waits()
    );
    for _ in 0..20 {
        send(&telegram, -100).await.unwrap();
    }

    let error = send(&telegram, -100).await.unwrap_err();

    assert_eq!(api_error(&error).error_code, 429);
    assert!(retry_after(&error) >= 1);
    assert!(api_error(&error).description.contains("client.pace(chat)"), "{error}");
    assert!(
        total(&telegram.waits()) <= Duration::from_secs(2),
        "{:?}",
        telegram.waits()
    );
    telegram.assert_sent_times("sendMessage", 25);
}

#[laravel::test(app = shared_budget)]
async fn budget_is_shared_within_an_update(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    app.telegram().text("/burst").await.assert_ok();

    let results = BURST.lock().unwrap().clone();
    assert!(
        total(&telegram.waits()) <= Duration::from_secs(3),
        "{:?}",
        telegram.waits()
    );
    assert_eq!(&results[..3], &[None, None, None], "{results:?}");
    assert_eq!(results.last(), Some(&Some(429)), "{results:?}");
    assert!(
        results.iter().filter(|result| result.is_some()).count() >= 2,
        "{results:?}"
    );
}

#[laravel::test(app = app)]
async fn telegram_429_is_retried(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail_with_retry_after("sendMessage", 2, 1);

    send(&telegram, 1).await.unwrap();

    telegram.assert_sent_times("sendMessage", 2);
    telegram.assert_waited(Duration::from_secs(2));
}

#[laravel::test(app = app)]
async fn long_retry_after_is_returned_not_waited(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail_with_retry_after("sendMessage", 60, 1);

    let error = send(&telegram, 1).await.unwrap_err();

    assert_eq!(api_error(&error).error_code, 429);
    assert_eq!(retry_after(&error), 60);
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn a_429_without_retry_after_is_not_retried(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail("sendMessage", 429, "Too Many Requests");

    let error = send(&telegram, 1).await.unwrap_err();

    assert_eq!(api_error(&error).error_code, 429);
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn retries_stop_after_three(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail_with_retry_after("sendMessage", 1, 10);

    let error = send(&telegram, 1).await.unwrap_err();

    assert_eq!(api_error(&error).error_code, 429);
    telegram.assert_sent_times("sendMessage", 4);
}

#[laravel::test(app = app)]
async fn uploads_are_retried(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.bot("default").fail_with_retry_after("sendPhoto", 1, 1);
    let params = SendPhotoParams::builder()
        .chat_id(1)
        .photo(PathBuf::from("/no/such/dir/cat.jpg"))
        .build();

    telegram.send_photo(&params).await.unwrap();

    let sent = telegram.sent("sendPhoto");
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|call| call.params["photo"] == json!({"path": "/no/such/dir/cat.jpg"}))
    );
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

#[laravel::test(app = cache_down)]
async fn pacing_survives_a_cache_outage(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    send(&telegram, 1).await.unwrap();

    telegram.assert_sent_times("sendMessage", 1);
    let logs = logs.text();
    assert!(logs.contains("WARN"), "{logs}");
    assert!(logs.contains("unpaced"), "{logs}");
}

#[laravel::test(app = app)]
async fn pace_lets_jobs_release(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    send(&telegram, 1).await.unwrap();
    send(&telegram, 1).await.unwrap();
    for _ in 0..3 {
        telegram.pace(1).await.unwrap().unwrap();
    }

    send(&telegram, 1).await.unwrap();
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    let first = telegram.pace(1).await.unwrap().unwrap_err();
    let second = telegram.pace(1).await.unwrap().unwrap_err();

    assert!(*first.retry_after() > Duration::from_millis(900), "{first:?}");
    assert!(*second.retry_after() > Duration::from_millis(900), "{second:?}");
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
}

#[laravel::test(app = unpaced)]
async fn pacing_can_be_turned_off(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for _ in 0..10 {
        send(&telegram, 1).await.unwrap();
    }

    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
    telegram.pace(1).await.unwrap().unwrap();
}

#[laravel::test(app = app)]
async fn the_plain_fake_never_paces(app: Application) {
    let telegram = app.swap(Telegram::fake());

    for _ in 0..50 {
        send(&telegram, 1).await.unwrap();
    }

    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
    telegram.assert_sent_times("sendMessage", 50);
}

#[laravel::test(app = app)]
async fn the_paced_fake_freezes_the_clock(app: Application) {
    let _telegram = app.swap(Telegram::fake().paced(&app));
    let before = laravel::now();

    std::thread::sleep(Duration::from_millis(5));

    assert_eq!(laravel::now(), before);
}
