mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use std::sync::Arc;
use std::time::Duration;

use laravel::cache;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;
use telegram_laravel::payments::{Payload, decode_payload, encode_payload};
use telegram_laravel::testing::__conversation::ConversationKey;
use telegram_laravel::testing::{__test_context, TelegramTestExt};
use telegram_laravel::{
    Bot, Button, Context, Conversation, Flow, Keyboard, Telegram, TelegramServiceProvider, decline, start,
};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum Order {
    Pro,
    Credits(u32),
}

impl Payload for Order {
    const PREFIX: &'static str = "order";
}

#[derive(Serialize, Deserialize, Debug)]
struct Note {
    text: String,
}

impl Payload for Note {
    const PREFIX: &'static str = "note";
}

fn noop(_: &mut Bot) {}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(noop)).create()
}

fn context(app: &Application, update: Value) -> (Context, Arc<Telegram>) {
    let telegram = app.swap(Telegram::fake());
    let ctx = __test_context("default", telegram.bot("default"), update);

    (ctx, telegram)
}

fn message(extra: Value) -> Value {
    let mut message = json!({
        "message_id": 1,
        "date": 0,
        "chat": {"id": 42, "type": "private"},
        "from": {"id": 7, "is_bot": false, "first_name": "Ada"},
    });
    message
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());

    json!({"update_id": 1, "message": message})
}

#[test]
fn payload_round_trips() {
    let data = encode_payload(&Order::Credits(5)).unwrap();

    assert_eq!(data, "order:Credits:5");
    assert_eq!(decode_payload::<Order>(&data).unwrap(), Order::Credits(5));
}

#[test]
fn payload_over_128_bytes_fails() {
    let error = encode_payload(&Note { text: "x".repeat(130) }).unwrap_err().to_string();

    assert!(
        error.contains("bytes of invoice payload, over Telegram's 128-byte limit"),
        "{error}"
    );
    assert!(
        error.contains("Store the details and put their id in the payload."),
        "{error}"
    );
}

#[test]
fn payload_between_64_and_128_bytes_is_fine() {
    let data = encode_payload(&Note { text: "x".repeat(100) }).unwrap();

    assert_eq!(data.len(), 105);
    assert_eq!(decode_payload::<Note>(&data).unwrap().text.len(), 100);
}

#[test]
fn decoding_the_wrong_prefix_names_the_payload_routes() {
    let error = decode_payload::<Order>("note:hi").unwrap_err().to_string();

    assert!(error.contains("invoice payload `note:hi`"), "{error}");
    assert!(error.contains("ctx.payload"), "{error}");
    assert!(!error.contains("button"), "{error}");
}

#[derive(Serialize, Deserialize)]
struct Basket {
    items: Vec<u32>,
}

impl Payload for Basket {
    const PREFIX: &'static str = "basket";
}

#[test]
fn payload_encoding_errors_say_invoice_payload() {
    let error = encode_payload(&Basket { items: vec![1] }).unwrap_err().to_string();

    assert!(error.contains("as invoice payload"), "{error}");
    assert!(error.contains("Invoice payload fields can be numbers"), "{error}");
    assert!(error.contains("put an id in the payload"), "{error}");
    assert!(!error.to_lowercase().contains("callback data"), "{error}");
    assert!(!error.contains("button"), "{error}");
}

#[test]
fn payload_decoding_errors_say_invoice_payload() {
    let error = decode_payload::<Note>("note:a\\qb").unwrap_err().to_string();

    assert!(error.contains("isn't an escape invoice payload uses"), "{error}");
    assert!(!error.contains("callback data"), "{error}");
}

#[laravel::test(app = app)]
async fn invoice_sends_stars(app: Application) {
    let (ctx, telegram) = context(&app, message(json!({"text": "/buy"})));

    ctx.invoice("Pro plan", "30 days of Pro", &Order::Pro, 250)
        .await
        .unwrap();

    telegram.assert_sent("sendInvoice", |params| {
        params["chat_id"] == 42
            && params["currency"] == "XTR"
            && params["provider_token"] == ""
            && params["payload"] == "order:Pro"
            && params["title"] == "Pro plan"
            && params["description"] == "30 days of Pro"
            && params["prices"] == json!([{"label": "Pro plan", "amount": 250}])
    });
}

#[laravel::test(app = app)]
async fn invoice_in_a_forum_topic_stays_in_it(app: Application) {
    let (ctx, telegram) = context(
        &app,
        message(json!({"text": "/buy", "is_topic_message": true, "message_thread_id": 9})),
    );

    ctx.invoice("Pro plan", "30 days of Pro", &Order::Pro, 250)
        .await
        .unwrap();

    telegram.assert_sent("sendInvoice", |params| params["message_thread_id"] == 9);
}

#[laravel::test(app = app)]
async fn invoice_takes_a_photo_and_a_keyboard(app: Application) {
    let (ctx, telegram) = context(&app, message(json!({"text": "/buy"})));
    let keyboard = Keyboard::new().row([Button::url("Terms", "https://example.com/terms")]);

    ctx.invoice("Pro plan", "30 days of Pro", &Order::Pro, 250)
        .photo("https://example.com/pro.png")
        .keyboard(keyboard)
        .await
        .unwrap();

    telegram.assert_sent("sendInvoice", |params| {
        params["photo_url"] == "https://example.com/pro.png"
            && params["reply_markup"]["inline_keyboard"][0][0]["text"] == "Terms"
    });
}

#[laravel::test(app = app)]
async fn invoice_encoding_errors_surface_when_awaited(app: Application) {
    let (ctx, telegram) = context(&app, message(json!({"text": "/buy"})));

    let error = ctx
        .invoice("Notes", "Notes", &Note { text: "x".repeat(130) }, 10)
        .await
        .unwrap_err();

    assert!(error.to_string().contains("128-byte limit"), "{error}");
    telegram.assert_sent_times("sendInvoice", 0);
}

#[laravel::test(app = app)]
async fn client_invoice_goes_to_the_given_chat(app: Application) {
    let telegram = app.swap(Telegram::fake());

    telegram
        .invoice(555, "Pro plan", "30 days of Pro", &Order::Credits(3), 99)
        .await
        .unwrap();

    telegram.assert_sent("sendInvoice", |params| {
        params["chat_id"] == 555 && params["payload"] == "order:Credits:3" && params["prices"][0]["amount"] == 99
    });
}

#[laravel::test(app = app)]
async fn invoice_link_and_refund(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("createInvoiceLink", json!("https://t.me/$abc"));

    let link = telegram
        .invoice_link("Pro plan", "30 days of Pro", &Order::Pro, 250)
        .await
        .unwrap();
    telegram.refund(1001, "ch_1").await.unwrap();

    assert_eq!(link, "https://t.me/$abc");
    telegram.assert_sent("createInvoiceLink", |params| {
        params["currency"] == "XTR" && params["payload"] == "order:Pro" && params["prices"][0]["amount"] == 250
    });
    telegram.assert_sent("refundStarPayment", |params| {
        params["user_id"] == 1001 && params["telegram_payment_charge_id"] == "ch_1"
    });
}

#[derive(Serialize, Deserialize, Debug)]
struct Gift;

impl Payload for Gift {
    const PREFIX: &'static str = "order";
}

#[derive(Serialize, Deserialize, Default)]
struct Survey {
    answers: u32,
}

impl Conversation for Survey {
    const NAME: &'static str = "survey";
    const CAPTURES_EVERYTHING: bool = true;

    async fn start(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        self.answers += 1;
        ctx.reply("survey").await?;

        Ok(Flow::Wait)
    }
}

async fn approve(_: Context) -> laravel::Result<()> {
    Ok(())
}

async fn sold_out(_: Context) -> laravel::Result<()> {
    Err(decline("Sold out, sorry"))
}

async fn broken(_: Context) -> laravel::Result<()> {
    Err(laravel::abort(500))
}

async fn slow(_: Context) -> laravel::Result<()> {
    tokio::time::sleep(Duration::from_secs(30)).await;

    Ok(())
}

async fn deliver(ctx: Context) -> laravel::Result<()> {
    let order: Order = ctx.payload()?;
    let payment = ctx.payment()?;
    ctx.reply(format!(
        "{order:?} {} {}",
        payment.total_amount, payment.telegram_payment_charge_id
    ))
    .await?;

    Ok(())
}

async fn blank_decline(_: Context) -> laravel::Result<()> {
    Err(decline("  "))
}

async fn onboard(ctx: Context) -> laravel::Result<()> {
    ctx.start(Survey::default()).await
}

async fn refunded(ctx: Context) -> laravel::Result<()> {
    let order: Order = ctx.payload()?;
    ctx.reply(format!("refunded {order:?}")).await?;

    Ok(())
}

async fn fallback(ctx: Context) -> laravel::Result<()> {
    ctx.reply("fallback").await?;

    Ok(())
}

fn with_routes(routes: fn(&mut Bot)) -> Application {
    configure(TelegramServiceProvider::routes(routes)).create()
}

fn checked() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(approve);
    })
}

fn declining() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(sold_out);
    })
}

fn blank_declining() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(blank_decline);
    })
}

fn onboarding() -> Application {
    with_routes(|bot| {
        bot.conversation::<Survey>();
        bot.paid::<Order, _>(onboard);
    })
}

fn failing() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(broken);
    })
}

fn slow_check() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(slow);
    })
}

fn paying() -> Application {
    with_routes(|bot| {
        bot.command("survey", start::<Survey>);
        bot.conversation::<Survey>();
        bot.paid::<Order, _>(deliver);
        bot.refunded::<Order, _>(refunded);
        bot.fallback(fallback);
    })
}

fn fallback_only() -> Application {
    with_routes(|bot| {
        bot.fallback(fallback);
    })
}

fn two_types_one_prefix() -> Application {
    with_routes(|bot| {
        bot.paid::<Order, _>(approve);
        bot.paid::<Gift, _>(approve);
    })
}

fn one_prefix_per_kind() -> Application {
    with_routes(|bot| {
        bot.pre_checkout::<Order, _>(approve);
        bot.paid::<Gift, _>(approve);
        bot.paid::<Gift, _>(approve);
    })
}

fn texts(telegram: &Telegram) -> Vec<String> {
    telegram
        .sent("sendMessage")
        .iter()
        .map(|call| call.params["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test(app = app)]
async fn unrouted_pre_checkout_is_approved(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    telegram.assert_approved();
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = checked)]
async fn passing_check_approves(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Credits(5), 250).await.assert_ok();

    telegram.assert_approved();
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = checked)]
async fn payload_of_another_type_is_approved_unchecked(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .pre_checkout(Note { text: "hi".into() }, 250)
        .await
        .assert_ok();

    telegram.assert_approved();
}

#[laravel::test(app = declining)]
async fn decline_sends_its_reason(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    telegram.assert_declined("Sold out, sorry");
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = failing)]
async fn failing_check_declines_generically(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .pre_checkout(Order::Pro, 250)
        .allow_errors()
        .await
        .assert_ok();

    telegram.assert_declined("Something went wrong. Please try again.");
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = failing)]
#[should_panic(expected = "The Telegram handler failed")]
async fn failing_check_is_a_handler_failure(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await;
}

#[laravel::test(app = slow_check)]
async fn slow_check_is_declined_after_eight_seconds(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    let started = tokio::time::Instant::now();

    let response = app.telegram().pre_checkout(Order::Pro, 250).allow_errors().await;

    response.assert_ok();
    assert_eq!(started.elapsed().as_secs(), 8);
    telegram.assert_declined("Something went wrong. Please try again.");
}

#[laravel::test(app = app)]
async fn answer_skips_pacing_but_is_counted(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));
    telegram.fail_with_retry_after("answerPreCheckoutQuery", 5, 1);

    app.telegram()
        .pre_checkout(Order::Pro, 250)
        .allow_errors()
        .await
        .assert_ok();

    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();
    for chat in 1..=28 {
        send(&telegram, chat).await;
    }
    assert!(telegram.waits().is_empty(), "{:?}", telegram.waits());

    send(&telegram, 29).await;
    assert_eq!(telegram.waits().len(), 1, "{:?}", telegram.waits());
}

async fn send(telegram: &Telegram, chat: i64) {
    let params = SendMessageParams::builder().chat_id(chat).text("hi").build();

    telegram.send_message(&params).await.unwrap();
}

#[laravel::test(app = checked)]
async fn in_flight_pre_checkout_is_left_to_the_running_copy(app: Application) -> laravel::Result<()> {
    let telegram = app.swap(Telegram::fake());
    cache::put("telegram:default:update:900", "running", Duration::from_secs(60)).await?;

    app.telegram()
        .update_id(900)
        .pre_checkout(Order::Pro, 250)
        .await
        .assert_ok();

    telegram.assert_not_sent("answerPreCheckoutQuery");

    Ok(())
}

#[laravel::test(app = paying)]
async fn paid_route_gets_the_payload_and_payment(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update_id(4242)
        .successful_payment(Order::Pro, 250)
        .await
        .assert_ok();

    assert_eq!(texts(&telegram), ["Pro 250 charge-4242"]);
}

#[laravel::test(app = paying)]
async fn payment_skips_the_active_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());
    app.telegram().text("/survey").await.assert_ok();

    app.telegram()
        .successful_payment(Order::Credits(3), 30)
        .await
        .assert_ok();

    assert!(
        texts(&telegram)[0].starts_with("Credits(3) 30 charge-"),
        "{:?}",
        texts(&telegram)
    );
    let survey = app
        .telegram()
        .conversation::<Survey>()
        .await
        .expect("the survey is active");
    assert_eq!(survey.answers, 0);
}

#[laravel::test(app = paying)]
async fn unrouted_payment_never_reaches_the_fallback(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .successful_payment(Note { text: "hi".into() }, 30)
        .await
        .assert_ok();

    telegram.assert_nothing_sent();
}

#[laravel::test(app = fallback_only)]
async fn payment_without_payment_routes_reaches_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().successful_payment(Order::Pro, 250).await.assert_ok();
    app.telegram().refunded_payment(Order::Pro, 250).await.assert_ok();
    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    assert!(texts(&telegram).is_empty(), "{:?}", texts(&telegram));
    telegram.assert_approved();
}

#[laravel::test(app = paying)]
async fn refunded_route_runs_on_a_refund(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().refunded_payment(Order::Pro, 250).await.assert_ok();

    assert_eq!(texts(&telegram), ["refunded Pro"]);
}

#[laravel::test(app = two_types_one_prefix)]
#[should_panic(
    expected = "The invoice payload prefix `order` is used by both bot.paid::<payments::Order>(..) and bot.paid::<payments::Gift>(..) on this bot"
)]
async fn one_prefix_for_two_payload_types_panics(_app: Application) {}

#[laravel::test(app = one_prefix_per_kind)]
async fn payment_kinds_have_their_own_prefixes(_app: Application) {}

#[laravel::test(app = blank_declining)]
async fn blank_decline_reason_is_generic(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await.assert_ok();

    telegram.assert_declined("Something went wrong. Please try again.");
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = onboarding)]
async fn paid_route_can_start_a_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().successful_payment(Order::Pro, 250).await.assert_ok();
    app.telegram().text("hello").await.assert_ok();

    assert_eq!(texts(&telegram), ["survey"]);
    let survey = app
        .telegram()
        .conversation::<Survey>()
        .await
        .expect("the survey is active");
    assert_eq!(survey.answers, 1);
}

#[laravel::test(app = paying)]
async fn redelivered_payment_is_delivered_once(app: Application) {
    let telegram = app.swap(Telegram::fake());

    for _ in 0..2 {
        app.telegram()
            .update_id(4300)
            .successful_payment(Order::Pro, 250)
            .await
            .assert_ok();
    }

    assert_eq!(texts(&telegram), ["Pro 250 charge-4300"]);
}

#[laravel::test(app = paying)]
async fn payment_while_the_payer_is_busy_retries_and_is_delivered_once(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    let key = ConversationKey::new("default", 1001, 0, 1001);
    let lock = cache::lock(&key.lock_name(), Duration::from_secs(30)).unwrap();
    assert!(lock.acquire().await.unwrap());

    app.telegram()
        .update_id(4400)
        .successful_payment(Order::Pro, 250)
        .allow_errors()
        .await
        .assert_status(503);
    assert!(texts(&telegram).is_empty(), "{:?}", texts(&telegram));

    assert!(lock.release().await.unwrap());
    for _ in 0..2 {
        app.telegram()
            .update_id(4400)
            .successful_payment(Order::Pro, 250)
            .await
            .assert_ok();
    }

    assert_eq!(texts(&telegram), ["Pro 250 charge-4400"]);
}

#[laravel::test(app = checked)]
async fn undecodable_payload_with_a_check_prefix_is_declined(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Gift, 250).await.assert_ok();

    telegram.assert_declined("Something went wrong. Please try again.");
    telegram.assert_sent_times("answerPreCheckoutQuery", 1);
}

#[laravel::test(app = paying)]
async fn undecodable_payload_with_a_paid_prefix_is_declined(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Gift, 250).await.assert_ok();

    telegram.assert_declined("Something went wrong. Please try again.");
}

#[laravel::test(app = one_prefix_per_kind)]
async fn payload_another_kind_of_route_decodes_is_approved(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Gift, 250).await.assert_ok();

    telegram.assert_approved();
}
