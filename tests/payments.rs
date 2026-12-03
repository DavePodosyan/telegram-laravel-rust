mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use std::sync::Arc;

use telegram_laravel::payments::{Payload, decode_payload, encode_payload};
use telegram_laravel::testing::__test_context;
use telegram_laravel::{Bot, Button, Context, Keyboard, Telegram, TelegramServiceProvider};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum Order {
    Pro,
    Credits(u32),
}

impl Payload for Order {
    const PREFIX: &'static str = "order";
}

#[derive(Serialize, Deserialize)]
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
