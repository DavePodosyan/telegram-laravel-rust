use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn start_greets_the_user(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| {
        p["chat_id"] == 1001 && p["text"] == "Hello, Test! Press the button to play ping-pong."
    });
}

#[laravel::test]
async fn start_offers_the_ping_button(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| {
        p["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "demo:ping"
    });
}

#[laravel::test]
async fn echo_repeats_its_arguments(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/echo hello there").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "hello there");
}

#[laravel::test]
async fn echo_without_arguments_explains_its_usage(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/echo").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Usage: /echo <text>");
}

#[laravel::test]
async fn ping_button_answers_pong(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().callback("demo:ping").await;

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "pong");
}

#[laravel::test]
async fn unknown_text_lists_the_commands(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("what can you do?").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"]
            .as_str()
            .is_some_and(|text| text.contains("/start") && text.contains("/echo") && text.contains("/ping"))
    });
}

#[laravel::test]
async fn updates_that_are_not_messages_get_no_reply(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update(json!({"channel_post": {
            "message_id": 1,
            "date": 1_700_000_000,
            "chat": {"id": -100, "type": "channel", "title": "News"},
            "text": "hello",
        }}))
        .await;

    app.telegram()
        .update(json!({"my_chat_member": {
            "chat": {"id": 1001, "type": "private", "first_name": "Test"},
            "from": {"id": 1001, "is_bot": false, "first_name": "Test"},
            "date": 1_700_000_000,
            "old_chat_member": {"status": "member", "user": {"id": 42, "is_bot": true, "first_name": "Bot"}},
            "new_chat_member": {"status": "kicked", "until_date": 0, "user": {"id": 42, "is_bot": true, "first_name": "Bot"}},
        }}))
        .await;

    telegram.assert_nothing_sent();
}

#[laravel::test]
async fn saying_hi_gets_a_greeting(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("Hi").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Hello, Test!");
}

#[laravel::test]
async fn other_messages_are_not_greeted(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("hill").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"].as_str().is_some_and(|text| text.starts_with("Commands:"))
    });
    telegram.assert_sent_times("sendMessage", 1);
}

fn last_text(telegram: &Telegram) -> String {
    telegram
        .sent("sendMessage")
        .last()
        .and_then(|call| call.params["text"].as_str().map(str::to_owned))
        .expect("a message was sent")
}

#[laravel::test]
async fn survey_asks_two_questions_then_summarises(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/survey").await;
    assert_eq!(last_text(&telegram), "What's your name?");

    app.telegram().text("Dav").await;
    assert_eq!(last_text(&telegram), "What's your favourite colour?");

    app.telegram().text("blue").await;
    let summary = last_text(&telegram);
    assert!(summary.contains("Dav") && summary.contains("blue"), "{summary}");

    app.telegram().text("hi").await;
    assert_eq!(last_text(&telegram), "Hello, Test!");
}

#[laravel::test]
async fn start_interrupts_the_survey(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/survey").await;
    app.telegram().text("/start").await;
    assert!(last_text(&telegram).starts_with("Hello, Test!"));

    app.telegram().text("Dav").await;
    assert!(last_text(&telegram).starts_with("Commands:"));
}

#[laravel::test]
async fn the_survey_expires_after_an_hour(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/survey").await;
    app.travel(61.minutes());
    app.telegram().text("hi").await;

    assert_eq!(last_text(&telegram), "Hello, Test!");
}
