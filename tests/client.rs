mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::json;

use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::{
    GetChatMemberCountParams, GetChatParams, SendChatActionParams, SendMessageParams,
};
use telegram_laravel::api::types::ChatAction;
use telegram_laravel::{Bot, Telegram, TelegramServiceProvider};

fn noop(_: &mut Bot) {}

fn build(provider: TelegramServiceProvider, envs: &[(&str, &str)]) -> Application {
    configure(provider).with_envs(envs.iter().copied()).create()
}

fn default_bot() -> Application {
    build(TelegramServiceProvider::routes(noop), &[])
}

fn admin_bot() -> Application {
    build(TelegramServiceProvider::new().bot("admin", noop), &[])
}

fn configured_username() -> Application {
    build(
        TelegramServiceProvider::routes(noop),
        &[("TELEGRAM_USERNAME", "my_bot")],
    )
}

const TOKEN: &str = "123456789:AAHdistinctiveTokenNeedle_xyz";

fn with_token() -> Application {
    build(TelegramServiceProvider::routes(noop), &[("TELEGRAM_TOKEN", TOKEN)])
}

fn message(text: &str) -> SendMessageParams {
    SendMessageParams::builder().chat_id(42).text(text).build()
}

#[laravel::test(app = default_bot)]
async fn send_message_is_recorded_and_returns_a_message(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let response = telegram.send_message(&message("hi")).await.unwrap();

    assert_eq!(response.result.message_id, 1);
    assert_eq!(response.result.chat.id, 42);
    assert_eq!(response.result.text.as_deref(), Some("hi"));

    let sent = telegram.sent("sendMessage");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].bot, "default");
    assert_eq!(sent[0].params["text"], "hi");
}

#[laravel::test(app = default_bot)]
async fn message_ids_count_up(app: Application) {
    let telegram = app.swap(Telegram::fake());

    telegram.send_message(&message("one")).await.unwrap();
    let second = telegram.send_message(&message("two")).await.unwrap();

    assert_eq!(second.result.message_id, 2);
}

#[laravel::test(app = default_bot)]
async fn bool_methods_return_true(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let params = SendChatActionParams::builder()
        .chat_id(42)
        .action(ChatAction::Typing)
        .build();

    assert!(telegram.send_chat_action(&params).await.unwrap().result);
}

#[laravel::test(app = default_bot)]
async fn respond_overrides_a_method(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("getChatMemberCount", json!(7));

    let count = telegram
        .get_chat_member_count(&GetChatMemberCountParams::builder().chat_id(5).build())
        .await
        .unwrap();

    assert_eq!(count.result, 7);
}

#[laravel::test(app = default_bot)]
async fn unconfigured_methods_fail_with_instructions(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let error = telegram
        .get_chat(&GetChatParams::builder().chat_id(5).build())
        .await
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("The Telegram fake has no response for `getChat`. Call telegram.respond with `getChat`"),
        "{error}"
    );
}

#[laravel::test(app = default_bot)]
async fn username_comes_from_get_me_and_is_not_recorded(app: Application) {
    let telegram = app.swap(Telegram::fake());

    assert_eq!(telegram.username().await.unwrap(), "default_test_bot");
    assert_eq!(telegram.username().await.unwrap(), "default_test_bot");
    assert!(telegram.sent("getMe").is_empty());
}

#[laravel::test(app = configured_username)]
async fn configured_username_skips_get_me(app: Application) {
    let telegram = app.swap(Telegram::fake());

    assert_eq!(telegram.username().await.unwrap(), "my_bot");
}

#[laravel::test(app = admin_bot)]
async fn named_bots_are_reached_with_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let admin = telegram.bot("admin");
    admin.send_message(&message("hi")).await.unwrap();

    assert_eq!(admin.bot_name(), "admin");
    assert_eq!(telegram.sent("sendMessage")[0].bot, "admin");
}

#[laravel::test(app = default_bot)]
async fn unknown_bots_fail_on_use(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let error = telegram
        .bot("nope")
        .send_message(&message("hi"))
        .await
        .unwrap_err()
        .to_string();

    assert!(error.contains("No Telegram bot named `nope`"), "{error}");
    assert!(error.contains("Registered bots: default"), "{error}");
}

#[laravel::test(app = admin_bot)]
async fn missing_default_bot_fails_on_use(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let error = telegram.send_message(&message("hi")).await.unwrap_err().to_string();

    assert!(error.contains("Registered bots: admin."), "{error}");
    assert!(error.contains("telegram.bot(name)"), "{error}");
}

#[laravel::test(app = default_bot)]
async fn missing_token_fails_on_use(app: Application) {
    let telegram = app.resolve::<Telegram>().await;
    let error = telegram.send_message(&message("hi")).await.unwrap_err().to_string();

    assert!(error.contains("Set TELEGRAM_TOKEN"), "{error}");
}

#[laravel::test(app = with_token)]
async fn tokens_stay_out_of_debug_output(app: Application) {
    let telegram = app.resolve::<Telegram>().await;

    let debug = format!("{:?} {:#?}", telegram.bot("default"), telegram.bot("default"));

    assert!(debug.contains("default"), "{debug}");
    assert!(!debug.contains(TOKEN), "{debug}");
    assert!(!debug.contains("distinctiveTokenNeedle"), "{debug}");
}

#[test]
#[should_panic(expected = "Telegram::fake() needs the test application")]
fn the_fake_needs_the_test_application() {
    Telegram::fake();
}

fn support_bot() -> Application {
    build(TelegramServiceProvider::new().bot("support", noop), &[])
}

#[laravel::test(app = support_bot)]
async fn missing_default_bot_hint_names_a_registered_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let error = telegram.send_message(&message("hi")).await.unwrap_err().to_string();

    assert!(error.contains("Registered bots: support."), "{error}");
}

#[laravel::test(app = default_bot)]
async fn package_hints_have_no_quotes_to_escape(app: Application) {
    let telegram = app.resolve::<Telegram>().await;
    let missing_token = telegram.send_message(&message("hi")).await.unwrap_err().to_string();
    let unknown_bot = telegram
        .bot("nope")
        .send_message(&message("hi"))
        .await
        .unwrap_err()
        .to_string();

    let telegram = app.swap(Telegram::fake());
    let no_response = telegram
        .get_chat(&GetChatParams::builder().chat_id(5).build())
        .await
        .unwrap_err()
        .to_string();

    for error in [missing_token, unknown_bot, no_response] {
        assert!(!error.contains("\\\""), "{error}");
        assert!(error.starts_with("Api Error ErrorResponse"), "{error}");
    }
}

#[laravel::test(app = admin_bot)]
async fn the_missing_default_hint_has_no_quotes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let error = telegram.send_message(&message("hi")).await.unwrap_err().to_string();

    assert!(!error.contains("\\\""), "{error}");
}

#[laravel::test(app = default_bot)]
async fn username_errors_carry_the_plain_description(app: Application) {
    let telegram = app.resolve::<Telegram>().await;

    let error = telegram.username().await.unwrap_err().to_string();

    assert_eq!(error, "Set TELEGRAM_TOKEN to use the `default` Telegram bot.");
}

#[laravel::test(app = default_bot)]
async fn direct_calls_show_frankensteins_display(app: Application) {
    let telegram = app.resolve::<Telegram>().await;

    let error = telegram.send_message(&message("hi")).await.unwrap_err();
    let expected = "Api Error ErrorResponse { ok: false, description: \"Set TELEGRAM_TOKEN to use the `default` Telegram bot.\", error_code: 500, parameters: None }";

    assert_eq!(error.to_string(), expected);
    assert_eq!(laravel::Error::from(error).to_string(), expected);
}

#[laravel::test(app = default_bot)]
async fn uploads_are_recorded_with_their_path(app: Application) {
    use telegram_laravel::api::methods::SendPhotoParams;

    let telegram = app.swap(Telegram::fake());
    let params = SendPhotoParams::builder()
        .chat_id(42)
        .photo(std::path::PathBuf::from("/no/such/dir/cat.jpg"))
        .build();

    telegram.send_photo(&params).await.unwrap();

    telegram.assert_sent("sendPhoto", |p| p["photo"] == json!({"path": "/no/such/dir/cat.jpg"}));
}

#[laravel::test(app = default_bot)]
async fn copy_message_returns_a_new_message_id(app: Application) {
    use telegram_laravel::api::methods::CopyMessageParams;

    let telegram = app.swap(Telegram::fake());
    let params = CopyMessageParams::builder()
        .chat_id(42)
        .from_chat_id(7)
        .message_id(3)
        .build();

    let copied = telegram.copy_message(&params).await.unwrap();

    assert_eq!(copied.result.message_id, 1);
}

#[laravel::test(app = default_bot)]
async fn media_groups_return_one_message_per_item(app: Application) {
    use telegram_laravel::api::input_media::{InputMediaPhoto, MediaGroupInputMedia};
    use telegram_laravel::api::methods::SendMediaGroupParams;

    let telegram = app.swap(Telegram::fake());
    let photo = |url: &str| MediaGroupInputMedia::Photo(InputMediaPhoto::builder().media(url.to_owned()).build());
    let params = SendMediaGroupParams::builder()
        .chat_id(42)
        .media(vec![
            photo("https://example.com/a.jpg"),
            photo("https://example.com/b.jpg"),
        ])
        .build();

    let messages = telegram.send_media_group(&params).await.unwrap().result;

    assert_eq!(messages.len(), 2);
    assert_eq!((messages[0].chat.id, messages[1].message_id), (42, 2));
}

#[laravel::test(app = default_bot)]
async fn live_location_edits_return_a_message(app: Application) {
    use telegram_laravel::api::methods::StopMessageLiveLocationParams;
    use telegram_laravel::api::response::MessageOrBool;

    let telegram = app.swap(Telegram::fake());
    let params = StopMessageLiveLocationParams::builder()
        .chat_id(42)
        .message_id(1)
        .build();

    let stopped = telegram.stop_message_live_location(&params).await.unwrap().result;

    assert!(matches!(stopped, MessageOrBool::Message(_)));
}
