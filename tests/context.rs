mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use std::sync::Arc;

use telegram_laravel::testing::{__test_context, __test_with_match};
use telegram_laravel::{Bot, Context, Telegram, TelegramServiceProvider};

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

fn callback() -> Value {
    json!({"update_id": 2, "callback_query": {
        "id": "cb-1",
        "from": {"id": 7, "is_bot": false, "first_name": "Ada"},
        "chat_instance": "ci",
        "data": "go",
        "message": {"message_id": 5, "date": 0, "chat": {"id": 99, "type": "private"}},
    }})
}

#[laravel::test(app = app)]
async fn text_falls_back_to_caption(app: Application) {
    let (ctx, _) = context(&app, message(json!({"text": "hello"})));
    assert_eq!(ctx.text(), Some("hello"));

    let (ctx, _) = context(&app, message(json!({"caption": "a photo"})));
    assert_eq!(ctx.text(), Some("a photo"));
    assert!(ctx.message().is_some());

    let (ctx, _) = context(&app, callback());
    assert_eq!(ctx.text(), None);
    assert!(ctx.message().is_none());
}

#[laravel::test(app = app)]
async fn from_and_chat_id_for_messages_and_callbacks(app: Application) {
    let (ctx, _) = context(&app, message(json!({"text": "hi"})));
    assert_eq!(ctx.from().unwrap().id, 7);
    assert_eq!(ctx.chat_id().unwrap(), 42);

    let (ctx, _) = context(&app, callback());
    assert_eq!(ctx.from().unwrap().id, 7);
    assert_eq!(ctx.chat_id().unwrap(), 99);
}

#[laravel::test(app = app)]
async fn from_fails_with_the_update_kind(app: Application) {
    let mut update = message(json!({}));
    update["edited_channel_post"] = update["message"].take();
    update["edited_channel_post"].as_object_mut().unwrap().remove("from");
    update.as_object_mut().unwrap().remove("message");
    let (ctx, _) = context(&app, update);

    let error = ctx.from().unwrap_err().to_string();
    assert_eq!(
        error,
        "This Telegram update (`edited_channel_post`) has no sender. Check ctx.update() before calling ctx.from()."
    );
    assert!(ctx.chat_id().is_ok());
}

#[laravel::test(app = app)]
async fn chat_id_fails_without_a_chat(app: Application) {
    let update = json!({"update_id": 3, "inline_query": {
        "id": "q", "from": {"id": 7, "is_bot": false, "first_name": "Ada"}, "query": "x", "offset": ""
    }});
    let (ctx, _) = context(&app, update);

    let error = ctx.chat_id().unwrap_err().to_string();
    assert!(
        error.contains("inline_query") && error.contains("ctx.chat_id()"),
        "{error}"
    );
}

#[laravel::test(app = app)]
async fn values_set_are_visible_to_clones(app: Application) {
    let (ctx, _) = context(&app, message(json!({"text": "hi"})));

    ctx.set(7u32);

    assert_eq!(ctx.clone().get::<u32>().unwrap(), 7);
    assert_eq!(__test_with_match(&ctx, None, None).get::<u32>().unwrap(), 7);
}

#[laravel::test(app = app)]
async fn get_names_the_missing_type(app: Application) {
    let (ctx, _) = context(&app, message(json!({"text": "hi"})));

    let error = ctx.get::<String>().unwrap_err().to_string();

    assert_eq!(
        error,
        "No `alloc::string::String` was set on this Telegram context. Set it in a middleware with ctx.set(value)."
    );
}

#[laravel::test(app = app)]
async fn with_match_attaches_command_args_and_callback_data(app: Application) {
    let (ctx, _) = context(&app, message(json!({"text": "/start a b"})));
    assert_eq!(ctx.command_args(), None);
    assert_eq!(ctx.callback_data(), None);

    let matched = __test_with_match(&ctx, Some("a b"), Some("go"));

    assert_eq!(matched.command_args(), Some("a b"));
    assert_eq!(matched.callback_data(), Some("go"));
    assert_eq!(matched.bot_name(), "default");
    assert_eq!(matched.api().bot_name(), "default");
}

#[laravel::test(app = app)]
async fn reply_sends_to_the_chat_with_options(app: Application) {
    let (ctx, telegram) = context(&app, message(json!({"text": "hi"})));

    let sent = ctx.reply("<b>x</b>").html().silent().await.unwrap();

    assert_eq!(sent.chat.id, 42);
    let calls = telegram.sent("sendMessage");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].bot, "default");
    assert_eq!(calls[0].params["chat_id"], 42);
    assert_eq!(calls[0].params["text"], "<b>x</b>");
    assert_eq!(calls[0].params["parse_mode"], "HTML");
    assert_eq!(calls[0].params["disable_notification"], true);
}

#[laravel::test(app = app)]
async fn reply_supports_markdown_keyboards_and_no_preview(app: Application) {
    use telegram_laravel::api::types::{InlineKeyboardButton, InlineKeyboardMarkup};

    let (ctx, telegram) = context(&app, message(json!({"text": "hi"})));
    let keyboard = InlineKeyboardMarkup::builder()
        .inline_keyboard(vec![vec![
            InlineKeyboardButton::builder().text("Go").callback_data("go").build(),
        ]])
        .build();

    ctx.reply("*x*")
        .markdown()
        .keyboard(keyboard)
        .no_preview()
        .await
        .unwrap();

    let params = &telegram.sent("sendMessage")[0].params;
    assert_eq!(params["parse_mode"], "MarkdownV2");
    assert_eq!(params["link_preview_options"]["is_disabled"], true);
    assert_eq!(params["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "go");
}

#[laravel::test(app = app)]
async fn reply_fails_without_a_chat(app: Application) {
    let update = json!({"update_id": 3, "inline_query": {
        "id": "q", "from": {"id": 7, "is_bot": false, "first_name": "Ada"}, "query": "x", "offset": ""
    }});
    let (ctx, telegram) = context(&app, update);

    assert!(ctx.reply("hi").await.is_err());
    assert!(telegram.sent("sendMessage").is_empty());
}

#[laravel::test(app = app)]
async fn answer_callback_uses_the_query_id(app: Application) {
    let (ctx, telegram) = context(&app, callback());

    ctx.answer_callback().text("Done").alert().await.unwrap();

    let calls = telegram.sent("answerCallbackQuery");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].params["callback_query_id"], "cb-1");
    assert_eq!(calls[0].params["text"], "Done");
    assert_eq!(calls[0].params["show_alert"], true);
}

#[laravel::test(app = app)]
async fn answer_callback_requires_a_callback_query(app: Application) {
    let (ctx, telegram) = context(&app, message(json!({"text": "hi"})));

    let error = ctx.answer_callback().await.unwrap_err().to_string();

    assert!(error.contains("callback query"), "{error}");
    assert!(telegram.sent("answerCallbackQuery").is_empty());
}

#[laravel::test(app = app)]
async fn reply_errors_carry_the_plain_description(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let ctx = __test_context("default", telegram.bot("nope"), message(json!({"text": "hi"})));

    let error = ctx.reply("hi").await.unwrap_err().to_string();

    assert_eq!(
        error,
        "No Telegram bot named `nope` is registered. Registered bots: default."
    );
}

#[laravel::test(app = app)]
async fn answer_callback_errors_carry_the_plain_description(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let ctx = __test_context("default", telegram.bot("nope"), callback());

    let error = ctx.answer_callback().await.unwrap_err().to_string();

    assert_eq!(
        error,
        "No Telegram bot named `nope` is registered. Registered bots: default."
    );
}
