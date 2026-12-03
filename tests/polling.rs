mod common;

use std::sync::Mutex;
use std::time::Duration;

use common::configure;
use laravel::cache;
use laravel::console::Signal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use telegram_laravel::testing::__conversation::ConversationKey;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, Conversation, Flow, TelegramServiceProvider};

#[derive(Default)]
struct Calls(Mutex<Vec<String>>);

impl Calls {
    async fn push(entry: impl Into<String>) -> laravel::Result<()> {
        laravel::resolve::<Calls>().await?.0.lock().unwrap().push(entry.into());

        Ok(())
    }

    async fn all() -> Vec<String> {
        laravel::resolve::<Calls>().await.unwrap().0.lock().unwrap().clone()
    }
}

/// Registered so every update takes the person's conversation lock.
#[derive(Default, Serialize, Deserialize)]
struct Idle;

impl Conversation for Idle {
    const NAME: &'static str = "idle";

    async fn start(&mut self, _ctx: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }

    async fn handle(&mut self, _ctx: Context) -> laravel::Result<Flow> {
        Ok(Flow::Pass)
    }
}

async fn ping(ctx: Context) -> laravel::Result<()> {
    ctx.reply("pong").await?;

    Ok(())
}

async fn fail(_ctx: Context) -> laravel::Result<()> {
    Err(laravel::abort_with(500, "the handler broke"))
}

async fn record(ctx: Context) -> laravel::Result<()> {
    let text = ctx.text().unwrap_or_default().to_owned();

    if text.ends_with("slow") {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    Calls::push(format!("{}:{text}", ctx.from()?.id)).await
}

fn routes(bot: &mut Bot) {
    bot.conversation::<Idle>();
    bot.command("ping", ping);
    bot.command("fail", fail);
    bot.message(record);
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes).bot("admin", routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn offsets(telegram: &Telegram) -> Vec<Value> {
    telegram
        .sent("getUpdates")
        .into_iter()
        .map(|call| call.params["offset"].clone())
        .collect()
}

#[laravel::test(app = app)]
async fn polls_and_handles_updates(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let id = app.telegram().text("/ping").enqueue().await;

    app.command("telegram:run --once")
        .await
        .assert_successful()
        .assert_error_output_contains("Polling @default_test_bot (bot `default`). Press Ctrl+C to stop.");

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == 1001 && p["text"] == "pong");
    telegram.assert_sent("getUpdates", |p| p["timeout"] == 0);
    assert_eq!(offsets(&telegram).last(), Some(&json!(id + 1)));

    app.command("telegram:run --once").await.assert_successful();

    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn refuses_while_a_webhook_is_set(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("getWebhookInfo", json!({"url": "https://x/y"}));

    app.command("telegram:run --once")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("https://x/y")
        .assert_error_output_contains("--delete-webhook")
        .assert_error_output_contains("telegram:webhook:remove");

    telegram.assert_not_sent("deleteWebhook");
    telegram.assert_not_sent("getUpdates");
}

#[laravel::test(app = app)]
async fn delete_webhook_flag_removes_it_first(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("getWebhookInfo", json!({"url": "https://x/y"}));

    app.command("telegram:run --once --delete-webhook")
        .await
        .assert_successful()
        .assert_error_output_contains("https://x/y")
        .assert_error_output_contains("pending updates are kept");

    telegram.assert_sent("deleteWebhook", |p| p["drop_pending_updates"] != true);
    telegram.assert_sent_in_order(&["getWebhookInfo", "deleteWebhook", "getUpdates"]);
}

#[laravel::test(app = app)]
async fn webhook_urls_hide_tokens(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond(
        "getWebhookInfo",
        json!({"url": "https://x/bot123456:ABCdefGHIjklMNOpqrSTUvwxYZ0123456789/hook"}),
    );

    app.command("telegram:run --once")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("https://x/bot<token>/hook")
        .assert_error_output_missing("ABCdefGHIjklMNOpqrSTUvwxYZ0123456789");
}

#[laravel::test(app = app)]
async fn an_empty_queue_waits_out_the_long_poll(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    let started = tokio::time::Instant::now();

    let _ = tokio::time::timeout(Duration::from_secs(45), app.command("telegram:run").into_future()).await;

    assert!(started.elapsed() >= Duration::from_secs(45));
    telegram.assert_sent_times("getUpdates", 2);
}

#[laravel::test(app = app)]
async fn same_person_runs_in_order_others_in_parallel(app: Application) {
    tokio::time::pause();
    app.swap(Telegram::fake());

    app.telegram().from(1).text("slow").enqueue().await;
    app.telegram().from(1).text("a").enqueue().await;
    app.telegram().from(1).text("b").enqueue().await;
    app.telegram().from(2).text("x").enqueue().await;

    app.command("telegram:run --once").await.assert_successful();

    assert_eq!(Calls::all().await, ["2:x", "1:slow", "1:a", "1:b"]);
}

#[laravel::test(app = app)]
async fn busy_updates_are_retried_in_order(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    let key = ConversationKey::new("default", 1, 0, 1);
    let lock = cache::lock(&key.lock_name(), Duration::from_secs(600)).unwrap();
    assert!(lock.acquire().await.unwrap());

    app.telegram().from(1).text("a").enqueue().await;
    let last = app.telegram().from(1).text("b").enqueue().await;

    let release = async {
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(Calls::all().await.is_empty());
        lock.release().await.unwrap();
    };
    let (result, ()) = tokio::join!(app.command("telegram:run --once").into_future(), release);

    result.assert_successful();
    assert_eq!(Calls::all().await, ["1:a", "1:b"]);
    assert_eq!(offsets(&telegram).last(), Some(&json!(last + 1)));
}

#[laravel::test(app = app)]
async fn handler_errors_still_confirm_the_update(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let id = app.telegram().text("/fail").enqueue().await;

    app.command("telegram:run --once").await.assert_successful();

    assert_eq!(offsets(&telegram).last(), Some(&json!(id + 1)));
}

#[laravel::test(app = app)]
async fn a_conflict_stops_polling(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("getUpdates", 409, "Conflict: terminated by other getUpdates request");

    app.command("telegram:run")
        .await
        .assert_failed()
        .assert_error_output_contains("Conflict: terminated by other getUpdates request");

    telegram.assert_sent_times("getUpdates", 1);
}

#[laravel::test(app = app)]
async fn a_malformed_token_stops_polling(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("getUpdates", 404, "Not Found");

    app.command("telegram:run")
        .await
        .assert_failed()
        .assert_error_output_contains("Check TELEGRAM_TOKEN");

    telegram.assert_sent_times("getUpdates", 1);
}

#[laravel::test(app = app)]
async fn a_stop_request_exits_successfully(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:run")
        .sends_signal(Signal::Interrupt)
        .await
        .assert_successful();

    telegram.assert_not_sent("sendMessage");
}

#[laravel::test(app = app)]
async fn a_stop_during_a_batch_finishes_and_confirms_it(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    app.telegram().from(1).text("slow").enqueue().await;
    let last = app.telegram().from(2).text("slow").enqueue().await;

    app.command("telegram:run")
        .sends_signal(Signal::Interrupt)
        .await
        .assert_successful()
        .assert_error_output_contains("Stopping after the updates in progress");

    assert_eq!(Calls::all().await.len(), 2);
    assert_eq!(offsets(&telegram).last(), Some(&json!(last + 1)));
}

#[laravel::test(app = app)]
async fn a_second_stop_during_a_batch_leaves_it_unconfirmed(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    app.telegram().from(1).text("slow").enqueue().await;
    let last = app.telegram().from(2).text("slow").enqueue().await;

    app.command("telegram:run")
        .sends_signal(Signal::Interrupt)
        .sends_signal(Signal::Interrupt)
        .await
        .assert_successful()
        .assert_error_output_contains("Telegram will send them again");

    assert!(
        !offsets(&telegram).contains(&json!(last + 1)),
        "{:?}",
        offsets(&telegram)
    );
}

#[laravel::test(app = app)]
async fn unknown_bot_lists_registered_bots(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:run nope --once")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`nope`")
        .assert_error_output_contains("admin, default");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = app)]
async fn other_bots_poll_their_own_updates(app: Application) {
    let telegram = app.swap(Telegram::fake());
    app.telegram().bot("admin").text("/ping").enqueue().await;

    app.command("telegram:run --once").await.assert_successful();
    telegram.assert_not_sent("sendMessage");

    app.command("telegram:run admin --once")
        .await
        .assert_successful()
        .assert_error_output_contains("(bot `admin`)");
    telegram
        .bot("admin")
        .assert_sent("sendMessage", |p| p["text"] == "pong");
}

#[laravel::test(app = app)]
async fn allowed_updates_are_passed_through(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:run --once --allowed-updates=message,callback_query")
        .await
        .assert_successful();

    telegram.assert_sent("getUpdates", |p| {
        p["allowed_updates"] == json!(["message", "callback_query"])
    });
}

#[laravel::test(app = app)]
async fn unknown_update_types_are_refused(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:run --once --allowed-updates=messages")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`messages`");

    telegram.assert_not_sent("getUpdates");
}

#[laravel::test(app = app)]
async fn no_allowed_updates_by_default(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:run --once").await.assert_successful();

    telegram.assert_sent("getUpdates", |p| p.get("allowed_updates").is_none());
}
