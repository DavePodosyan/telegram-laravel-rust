mod common;
#[path = "common/outage.rs"]
mod outage;

use common::configure;
use laravel::cache;
use laravel::notification;
use laravel::notification::Receives;
use laravel::rate_limit::TooManyAttempts;
use outage::Outage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use telegram_laravel::api::types::ChatId;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{
    Button, CallbackData, Keyboard, TelegramChannel, TelegramError, TelegramMessage, TelegramServiceProvider,
};

fn app() -> Application {
    configure(TelegramServiceProvider::routes(|_| {})).create()
}

fn two_bots() -> Application {
    configure(
        TelegramServiceProvider::new()
            .bot("default", |_| {})
            .bot("admin", |_| {}),
    )
    .create()
}

fn short_budget() -> Application {
    configure(TelegramServiceProvider::routes(|_| {}))
        .with_env("TELEGRAM_MAX_WAIT", "1")
        .create()
}

fn cache_down() -> Application {
    configure(TelegramServiceProvider::routes(|_| {}))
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

fn unpaced() -> Application {
    configure(TelegramServiceProvider::routes(|_| {}))
        .with_env("TELEGRAM_PACING", "false")
        .create()
}

struct Member {
    chat: Option<ChatId>,
}

impl Member {
    fn in_chat(chat: impl Into<ChatId>) -> Self {
        Self {
            chat: Some(chat.into()),
        }
    }
}

impl Receives<TelegramChannel> for Member {
    fn route(&self) -> Option<ChatId> {
        self.chat.clone()
    }
}

#[derive(Serialize, Deserialize)]
struct Show {
    id: String,
}

impl CallbackData for Show {
    const PREFIX: &'static str = "show";
}

fn show() -> Show {
    Show { id: "7".to_owned() }
}

/// Sends the invoice text with every text option set.
struct Paid;

#[notification]
impl Paid {
    #[via(TelegramChannel)]
    fn telegram(&self, _member: &Member) -> TelegramMessage {
        TelegramMessage::text("Invoice <b>#7</b> is paid.")
            .html()
            .silent()
            .keyboard(Keyboard::new().row([Button::data("Show", show())]))
    }
}

/// Sends whatever message it holds.
struct Notify(TelegramMessage);

#[notification]
impl Notify {
    #[via(TelegramChannel)]
    fn telegram(&self, _member: &Member) -> TelegramMessage {
        self.0.clone()
    }
}

fn hello() -> Notify {
    Notify(TelegramMessage::text("Hello"))
}

#[laravel::test(app = app)]
async fn text_notification_is_sent_with_its_options(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&Member::in_chat(42)).send(Paid).await.unwrap();

    let data = telegram_laravel::callback_data::encode(&show()).unwrap();
    assert!(data.starts_with("show:"), "{data}");
    telegram.assert_sent("sendMessage", |params| {
        params["chat_id"] == 42
            && params["text"] == "Invoice <b>#7</b> is paid."
            && params["parse_mode"] == "HTML"
            && params["disable_notification"] == true
            && params["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == data.as_str()
    });
    let sent = &telegram.sent("sendMessage")[0].params;
    let decoded: Show = telegram_laravel::callback_data::decode(
        sent["reply_markup"]["inline_keyboard"][0][0]["callback_data"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(decoded.id, "7");
}

#[laravel::test(app = app)]
async fn file_notification_is_sent_with_its_caption(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&Member::in_chat(42))
        .send(Notify(TelegramMessage::document("file-id").caption("Report")))
        .await
        .unwrap();

    telegram.assert_sent("sendDocument", |params| {
        params["chat_id"] == 42 && params["document"] == "file-id" && params["caption"] == "Report"
    });
}

#[laravel::test(app = app)]
async fn queued_notification_sends_the_same_request(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let member = Member::in_chat(42);

    notification::to(&member).send(Paid).await.unwrap();
    notification::to(&member)
        .queue(Paid)
        .on_connection("sync")
        .await
        .unwrap();

    let sent: Vec<Value> = telegram
        .sent("sendMessage")
        .into_iter()
        .map(|call| call.params)
        .collect();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], sent[1]);
}

#[laravel::test(app = app)]
async fn queueing_an_invalid_keyboard_fails_before_dispatch(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let message =
        TelegramMessage::text("Hi").keyboard(Keyboard::new().row([Button::data("Show", Show { id: "x".repeat(100) })]));

    let error = notification::to(&Member::in_chat(42))
        .queue(Notify(message))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("64-byte limit"), "{error}");
    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn a_notifiable_without_a_chat_is_skipped(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&Member { chat: None }).send(hello()).await.unwrap();

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn a_channel_username_route_is_sent_as_is(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&Member::in_chat("@news".to_owned()))
        .send(hello())
        .await
        .unwrap();

    telegram.assert_sent("sendMessage", |params| params["chat_id"] == "@news");
}

#[laravel::test(app = two_bots)]
async fn the_bot_option_sends_from_that_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&Member::in_chat(42))
        .send(Notify(TelegramMessage::text("Hello").bot("admin")))
        .await
        .unwrap();

    telegram
        .bot("admin")
        .assert_sent("sendMessage", |params| params["text"] == "Hello");
    telegram.bot("default").assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn an_unknown_bot_fails_with_the_registered_names(app: Application) {
    app.swap(Telegram::fake());

    let error = notification::to(&Member::in_chat(42))
        .send(Notify(TelegramMessage::text("Hello").bot("nope")))
        .await
        .unwrap_err();

    assert!(error.to_string().contains("No Telegram bot named `nope`"), "{error}");
}

#[laravel::test(app = app)]
async fn a_blocked_user_fails_with_a_telegram_error(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");

    let error = notification::to(&Member::in_chat(42)).send(hello()).await.unwrap_err();

    assert!(error.is_blocked(), "{error}");
}

#[laravel::test(app = app)]
async fn notification_fake_records_the_message(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let notifications = notification::fake();
    let member = Member::in_chat(42);

    notification::to(&member).send(Paid).await.unwrap();

    notifications.assert_sent_to_where::<Paid>(&member, |sent| {
        sent.message::<TelegramChannel>()
            .is_some_and(|message| message.body() == Some("Invoice <b>#7</b> is paid."))
    });
    telegram.assert_nothing_sent();
}

#[laravel::test(app = short_budget)]
async fn flood_limit_fails_with_too_many_attempts(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    // A group: a private chat's 1-message-a-second refill always fits the 1 s budget.
    let member = Member::in_chat(-100);

    let mut failure = None;
    for _ in 0..30 {
        if let Err(error) = notification::to(&member).send(hello()).await {
            failure = Some(error);
            break;
        }
    }

    let error = failure.expect("the flood limit refused a notification");
    assert!(error.downcast_ref::<TooManyAttempts>().is_some(), "{error}");
    telegram.assert_sent_times("sendMessage", 20);
}

#[laravel::test(app = unpaced)]
async fn telegrams_own_429_stays_a_telegram_error(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 429, "Too Many Requests: retry after 5");

    let error = notification::to(&Member::in_chat(42)).send(hello()).await.unwrap_err();

    assert!(error.is_rate_limited(), "{error}");
    assert!(error.downcast_ref::<TooManyAttempts>().is_none(), "{error}");
}

#[laravel::test(app = cache_down)]
async fn a_cache_outage_keeps_telegrams_429(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail("sendMessage", 429, "Too Many Requests: retry after 5");

    let error = notification::to(&Member::in_chat(42)).send(hello()).await.unwrap_err();

    assert!(error.is_rate_limited(), "{error}");
    assert!(error.downcast_ref::<TooManyAttempts>().is_none(), "{error}");
}
