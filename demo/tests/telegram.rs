use app::telegram::burst::BurstMessage;
use app::telegram::commands::Ping;
use app::telegram::settings::{Lang, Settings, SettingsAction};
use app::telegram::shop::Purchase;
use laravel::queue;
use laravel::rate_limit::TooManyAttempts;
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
        p["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "ping"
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
async fn ping_button_is_typed(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/ping").await;
    telegram.assert_sent("sendMessage", |p| {
        p["text"] == "Ping?" && p["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "ping"
    });

    app.telegram().tap(Ping).await;

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "pong");
    telegram.assert_sent_times("answerCallbackQuery", 1);
}

#[laravel::test]
async fn old_ping_buttons_are_still_answered(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().callback("demo:ping").await;

    telegram.assert_sent("answerCallbackQuery", |p| p.get("text").is_none());
    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_not_sent("sendMessage");
}

#[laravel::test]
async fn unknown_text_lists_the_commands(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("what can you do?").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"].as_str().is_some_and(|text| {
            text.contains("/start") && text.contains("/echo") && text.contains("/ping") && text.contains("/settings")
        })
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

fn last_edit(telegram: &Telegram) -> String {
    telegram
        .sent("editMessageText")
        .last()
        .and_then(|call| call.params["text"].as_str().map(str::to_owned))
        .expect("the menu was redrawn")
}

#[laravel::test]
async fn settings_menu_switches_language(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await;
    telegram.assert_sent("sendMessage", |p| {
        p["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("Language: English"))
    });

    app.telegram().tap(SettingsAction::Languages).await;
    assert_eq!(last_edit(&telegram), "Pick a language");

    telegram.assert_sent("editMessageText", |p| {
        p["reply_markup"].to_string().contains("✓ English")
    });

    app.telegram().tap(SettingsAction::Pick(Lang::De)).await;

    assert!(last_edit(&telegram).starts_with("Language: Deutsch"));
    let settings = app.telegram().menu::<Settings>().await.expect("the menu is open");
    assert_eq!(settings.lang, Lang::De);
}

#[laravel::test]
async fn settings_menu_toggles_notifications(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await;
    app.telegram().tap(SettingsAction::ToggleNotifications).await;

    assert!(last_edit(&telegram).contains("Notifications: on"));
    assert!(
        app.telegram()
            .menu::<Settings>()
            .await
            .expect("the menu is open")
            .notifications
    );

    app.telegram().tap(SettingsAction::ToggleNotifications).await;

    assert!(last_edit(&telegram).contains("Notifications: off"));
}

#[laravel::test]
async fn settings_menu_closes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await;
    app.telegram().tap(SettingsAction::Done).await;

    telegram.assert_sent("editMessageReplyMarkup", |p| {
        p["reply_markup"]["inline_keyboard"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test]
async fn commands_have_descriptions(app: Application) {
    app.swap(Telegram::fake());

    let result = app.command("telegram:commands:sync --dry-run").await;

    result.assert_successful();
    for command in [
        "/ping - ",
        "/settings - ",
        "/survey - ",
        "/burst - ",
        "/buy - ",
        "/refund - ",
        "/paysupport - ",
    ] {
        result.assert_output_contains(command);
    }
}

#[laravel::test]
async fn burst_sends_forty_messages(app: Application) {
    let telegram = app.swap(Telegram::fake());
    let queue = queue::fake();

    app.telegram().text("/burst").await;

    let first = queue.pushed::<BurstMessage>().remove(0);
    let rest = first.chain();
    let jobs: Vec<_> = std::iter::once((first.job().chat_id, first.job().number))
        .chain(
            (0..rest.len())
                .filter_map(|index| rest.get::<BurstMessage>(index))
                .map(|job| (job.chat_id, job.number)),
        )
        .collect();
    assert_eq!(jobs.len(), 40);
    for (chat_id, number) in jobs {
        assert_eq!(chat_id, 1001);
        app.job(BurstMessage { chat_id, number }).await.assert_succeeded();
    }

    let texts: Vec<_> = telegram
        .sent("sendMessage")
        .into_iter()
        .filter(|call| call.params["chat_id"] == 1001)
        .map(|call| call.params["text"].as_str().unwrap_or_default().to_owned())
        .collect();
    let expected: Vec<_> = (1..=40).map(|number| format!("Message {number} of 40")).collect();
    assert_eq!(texts, expected);
}

#[laravel::test]
async fn burst_messages_are_released_at_the_flood_limit(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    for number in 1..=3 {
        app.job(BurstMessage { chat_id: 1001, number }).await.assert_succeeded();
    }
    app.job(BurstMessage {
        chat_id: 1001,
        number: 4,
    })
    .await
    .assert_failed_with::<TooManyAttempts>();

    telegram.assert_sent_times("sendMessage", 3);
}

#[laravel::test]
async fn burst_stops_when_the_chat_is_unreachable(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");

    app.job(BurstMessage {
        chat_id: 1001,
        number: 1,
    })
    .await
    .assert_succeeded();
}

#[laravel::test]
async fn buy_sends_a_one_star_invoice(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/buy").await;

    telegram.assert_sent("sendInvoice", |p| {
        p["chat_id"] == 1001 && p["title"] == "Test purchase" && p["currency"] == "XTR" && p["prices"][0]["amount"] == 1
    });
}

#[laravel::test]
async fn pre_checkout_is_approved(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Purchase::Test, 1).await;

    telegram.assert_approved();
}

#[laravel::test]
async fn payment_then_refund(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().successful_payment(Purchase::Test, 1).update_id(42).await;
    telegram.assert_sent("sendMessage", |p| p["text"] == "Thanks! Payment received.");

    app.telegram().text("/refund").await;

    telegram.assert_sent("refundStarPayment", |p| {
        p["user_id"] == 1001 && p["telegram_payment_charge_id"] == "charge-42"
    });
    telegram.assert_sent("sendMessage", |p| p["text"] == "Refunded.");

    app.telegram().text("/refund").await;

    telegram.assert_sent_times("refundStarPayment", 1);
    let replies = telegram.sent("sendMessage");
    assert_eq!(replies.last().unwrap().params["text"], "Nothing to refund.");
}

#[laravel::test]
async fn refund_without_payment(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/refund").await;

    telegram.assert_not_sent("refundStarPayment");
    telegram.assert_sent("sendMessage", |p| p["text"] == "Nothing to refund.");
}

#[laravel::test]
async fn paysupport_replies(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/paysupport").await;

    telegram.assert_sent("sendMessage", |p| {
        p["text"] == "For payment help, message the bot's owner."
    });
}

#[laravel::test]
async fn photo_is_downloaded(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.file("photo-large", b"12345".to_vec());

    app.telegram()
        .update(serde_json::json!({
            "message": {
                "message_id": 7,
                "date": 0,
                "chat": { "id": 1001, "type": "private", "first_name": "Test" },
                "from": { "id": 1001, "is_bot": false, "first_name": "Test" },
                "photo": [
                    { "file_id": "photo-small", "file_unique_id": "s", "width": 10, "height": 10, "file_size": 2 },
                    { "file_id": "photo-large", "file_unique_id": "l", "width": 90, "height": 90, "file_size": 5 }
                ]
            }
        }))
        .await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Got a photo of 5 bytes.");
}

#[laravel::test]
async fn photo_is_sent_with_a_caption(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/photo").await;

    telegram.assert_sent("sendPhoto", |p| {
        p["chat_id"] == 1001
            && p["photo"].as_str().is_some_and(|url| url.starts_with("https://"))
            && p["caption"] == "A cat, from Wikimedia Commons."
    });
}

#[laravel::test]
async fn menu_offers_a_reply_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/menu").await;

    telegram.assert_sent("sendMessage", |p| {
        let keyboard = &p["reply_markup"]["keyboard"];

        keyboard[0][0]["text"] == "⚙️ Settings"
            && keyboard[0][1]["text"] == "❓ Help"
            && keyboard[1][0]["text"] == "Hide"
    });
}

#[laravel::test]
async fn settings_button_opens_the_settings_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("⚙️ Settings").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Language: English\nNotifications: off");
    assert!(app.telegram().menu::<Settings>().await.is_some());
}

#[laravel::test]
async fn help_button_shows_the_help_text(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("❓ Help").await;

    assert!(last_text(&telegram).starts_with("Commands:"));
}

#[laravel::test]
async fn hide_button_removes_the_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("Hide").await;

    telegram.assert_sent("sendMessage", |p| p["reply_markup"]["remove_keyboard"] == true);
}

#[laravel::test]
async fn blocking_the_bot_is_not_answered(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().membership(Membership::Blocked).await;

    telegram.assert_nothing_sent();
}

#[laravel::test]
async fn an_empty_inline_query_gets_no_results(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("").await;

    telegram.assert_answered_inline(|p| p["results"].as_array().is_some_and(|r| r.is_empty()));
}

#[laravel::test]
async fn inline_queries_get_two_articles_that_echo_the_query(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().inline_query("Hello").await;

    telegram.assert_answered_inline(|p| {
        p["results"].as_array().is_some_and(|results| results.len() == 2)
            && p["results"][0]["title"] == "HELLO"
            && p["results"][1]["input_message_content"]["message_text"] == "hello"
    });
}

#[laravel::test]
async fn service_messages_get_no_help_text(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update(serde_json::json!({
            "message": {
                "message_id": 7,
                "date": 0,
                "chat": { "id": -1001000000001_i64, "type": "supergroup", "title": "Test group" },
                "from": { "id": 1001, "is_bot": false, "first_name": "Test" },
                "left_chat_member": { "id": 42, "is_bot": true, "first_name": "Demo bot" }
            }
        }))
        .await;

    telegram.assert_nothing_sent();
}
