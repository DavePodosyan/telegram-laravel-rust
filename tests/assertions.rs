mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use common::configure;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::{GetChatMemberCountParams, SendMessageParams};
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Client, Context, TelegramServiceProvider};

const NEEDS_FAKE: &str =
    "Telegram assertions need the fake. Swap it in first: let telegram = app.swap(Telegram::fake());";

async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("welcome").await?;

    Ok(())
}

fn default_routes(bot: &mut Bot) {
    bot.command("start", start);
}

fn app() -> Application {
    configure(
        TelegramServiceProvider::new()
            .bot("default", default_routes)
            .bot("support", default_routes),
    )
    .create()
}

fn panic_message(run: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(run)).expect_err("the assertion should panic");

    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or_default()
}

#[laravel::test(app = app)]
async fn assert_sent_passes_when_the_check_matches(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "welcome" && p["chat_id"] == 1001);
}

#[laravel::test(app = app)]
#[should_panic(expected = "but it wasn't sent")]
async fn assert_sent_fails_when_the_check_rejects(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "goodbye");
}

#[laravel::test(app = app)]
async fn assert_sent_times_passes_on_the_exact_count(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;
    app.telegram().text("/start").await;

    telegram.assert_sent_times("sendMessage", 2);
    telegram.assert_sent_times("sendPhoto", 0);
}

#[laravel::test(app = app)]
#[should_panic(expected = "to send `sendMessage` 3 time(s), but it was sent 1 time(s)")]
async fn assert_sent_times_fails_on_another_count(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent_times("sendMessage", 3);
}

#[laravel::test(app = app)]
async fn assert_not_sent_passes_for_other_methods(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_not_sent("sendPhoto");
}

#[laravel::test(app = app)]
#[should_panic(expected = "not to send `sendMessage`, but it was sent 1 time(s)")]
async fn assert_not_sent_fails_when_sent(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_not_sent("sendMessage");
}

#[laravel::test(app = app)]
async fn assert_nothing_sent_passes_on_a_quiet_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("hello").await;

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn internal_username_lookups_are_not_calls(app: Application) {
    let telegram = app.swap(Telegram::fake());

    telegram.username().await.unwrap();

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
#[should_panic(expected = "to send nothing, but it made 1 call(s)")]
async fn assert_nothing_sent_fails_after_a_send(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn failure_messages_list_every_call(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;
    app.telegram().bot("support").text("/start").await;

    let message = panic_message(|| telegram.assert_sent("sendPhoto", |_| true));

    assert!(
        message.starts_with("Expected the Telegram bot to send `sendPhoto` matching the check, but it wasn't sent."),
        "{message}"
    );
    assert!(message.contains("Calls made:"), "{message}");
    assert!(
        message.contains("  default: sendMessage {\"chat_id\":1001,\"text\":\"welcome\"}"),
        "{message}"
    );
    assert!(
        message.contains("  support: sendMessage {\"chat_id\":1001,\"text\":\"welcome\"}"),
        "{message}"
    );
}

#[laravel::test(app = app)]
async fn failure_messages_say_when_nothing_was_called(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let message = panic_message(|| telegram.assert_sent("sendMessage", |_| true));

    assert!(message.ends_with("Calls made: none"), "{message}");
}

#[laravel::test(app = app)]
async fn per_bot_assertions_only_see_that_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().bot("support").text("/start").await;

    telegram.assert_sent_times("sendMessage", 1);
    telegram.bot("default").assert_nothing_sent();
    telegram.bot("support").assert_sent_times("sendMessage", 1);
    telegram
        .bot("support")
        .assert_sent("sendMessage", |p| p["text"] == "welcome");
    assert_eq!(telegram.bot("support").sent("sendMessage").len(), 1);
    assert!(telegram.sent("getMe").is_empty());

    let message = panic_message(|| telegram.bot("support").assert_not_sent("sendMessage"));

    assert!(
        message.starts_with("Expected the `support` bot not to send `sendMessage`"),
        "{message}"
    );
    assert!(message.contains("  support: sendMessage"), "{message}");
}

#[laravel::test(app = app)]
async fn the_default_bot_is_reached_through_deref(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().bot("support").text("/start").await;

    telegram.bot("default").assert_nothing_sent();
    assert!(telegram.bot("default").sent("sendMessage").is_empty());
}

#[laravel::test(app = app)]
async fn assertions_on_a_real_client_explain_the_fake(app: Application) {
    let telegram = app.resolve::<Telegram>().await;
    let client = telegram.bot("support");

    assert_eq!(panic_message(|| telegram.assert_nothing_sent()), NEEDS_FAKE);
    assert_eq!(panic_message(|| telegram.assert_not_sent("sendMessage")), NEEDS_FAKE);
    assert_eq!(
        panic_message(|| telegram.assert_sent_times("sendMessage", 0)),
        NEEDS_FAKE
    );
    assert_eq!(
        panic_message(|| telegram.assert_sent("sendMessage", |_| true)),
        NEEDS_FAKE
    );
    assert_eq!(panic_message(|| drop(telegram.sent("sendMessage"))), NEEDS_FAKE);
    assert_eq!(panic_message(|| client.assert_nothing_sent()), NEEDS_FAKE);
    assert_eq!(panic_message(|| client.assert_not_sent("sendMessage")), NEEDS_FAKE);
    assert_eq!(panic_message(|| client.assert_sent_times("sendMessage", 0)), NEEDS_FAKE);
    assert_eq!(
        panic_message(|| client.assert_sent("sendMessage", |_| true)),
        NEEDS_FAKE
    );
    assert_eq!(panic_message(|| drop(client.sent("sendMessage"))), NEEDS_FAKE);
}

#[laravel::test(app = app)]
async fn respond_on_a_real_telegram_explains_the_fake(app: Application) {
    let telegram = app.resolve::<Telegram>().await;

    let message = panic_message(|| telegram.respond("getChatMemberCount", json!(3)));

    assert_eq!(
        message,
        "Telegram::respond() needs the fake. Swap it in first: let telegram = app.swap(Telegram::fake());"
    );
}

#[laravel::test(app = app)]
async fn assertions_on_an_unregistered_bot_panic(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let typo = telegram.bot("typo");
    let expected = "No Telegram bot named `typo` is registered. Registered bots: default, support.";

    assert_eq!(panic_message(|| typo.assert_nothing_sent()), expected);
    assert_eq!(panic_message(|| typo.assert_not_sent("sendMessage")), expected);
    assert_eq!(panic_message(|| typo.assert_sent_times("sendMessage", 0)), expected);
    assert_eq!(panic_message(|| typo.assert_sent("sendMessage", |_| true)), expected);
    assert_eq!(panic_message(|| drop(typo.sent("sendMessage"))), expected);
}

fn support_only() -> Application {
    configure(TelegramServiceProvider::new().bot("support", default_routes)).create()
}

#[laravel::test(app = support_only)]
async fn assertions_on_a_missing_default_bot_panic(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let default: &Client = &telegram;

    let message = panic_message(|| default.assert_nothing_sent());

    assert!(
        message.starts_with("No Telegram bot named `default` is registered. Registered bots: support."),
        "{message}"
    );
}

#[laravel::test(app = app)]
#[should_panic(expected = "Forbidden: bot was blocked by the user")]
async fn fail_makes_calls_error(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");

    app.telegram().text("/start").await;
}

#[laravel::test(app = app)]
async fn failures_carry_the_code_and_persist(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");
    let params = SendMessageParams::builder().chat_id(1001).text("hi").build();

    for _ in 0..2 {
        match telegram.send_message(&params).await {
            Err(telegram_laravel::api::Error::Api(response)) => {
                assert_eq!(response.error_code, 403);
                assert_eq!(response.description, "Forbidden: bot was blocked by the user");
            }
            other => panic!("expected a 403, got {other:?}"),
        }
    }

    telegram.assert_sent_times("sendMessage", 2);
}

#[laravel::test(app = app)]
async fn respond_replaces_a_failure(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("getChatMemberCount", 400, "Bad Request: chat not found");
    telegram.respond("getChatMemberCount", json!(3));

    let params = GetChatMemberCountParams::builder().chat_id(1001).build();

    assert_eq!(telegram.get_chat_member_count(&params).await.unwrap().result, 3);
}

#[laravel::test(app = app)]
async fn client_failures_only_affect_that_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram
        .bot("support")
        .fail("sendMessage", 403, "Forbidden: bot was blocked by the user");

    app.telegram().text("/start").await.assert_ok();
    app.telegram()
        .bot("support")
        .text("/start")
        .allow_errors()
        .await
        .assert_ok();

    telegram.bot("default").assert_sent_times("sendMessage", 1);
    telegram.bot("support").assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn assert_sent_in_order_passes_on_the_relative_order(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;
    app.telegram().bot("support").text("/start").await;
    let params = GetChatMemberCountParams::builder().chat_id(1001).build();
    telegram.get_chat_member_count(&params).await.ok();

    telegram.assert_sent_in_order(&["sendMessage", "getChatMemberCount"]);
    telegram.assert_sent_in_order(&["sendMessage", "sendMessage"]);
    telegram.bot("support").assert_sent_in_order(&["sendMessage"]);
}

#[laravel::test(app = app)]
async fn assert_sent_in_order_fails_on_another_order(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;
    telegram.bot("support").assert_nothing_sent();

    let message = panic_message(|| telegram.assert_sent_in_order(&["getMe", "sendMessage"]));
    assert!(
        message.starts_with("Expected the Telegram bot to send `getMe`, `sendMessage` in that order"),
        "{message}"
    );
    assert!(message.contains("  default: sendMessage"), "{message}");

    let message = panic_message(|| telegram.bot("support").assert_sent_in_order(&["sendMessage"]));
    assert!(
        message.starts_with("Expected the `support` bot to send `sendMessage` in that order"),
        "{message}"
    );
}
