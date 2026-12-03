mod common;

use std::time::Duration;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::json;

use telegram_laravel::api;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;
use telegram_laravel::api::response::{ErrorResponse, ResponseParameters};
use telegram_laravel::prelude::TelegramError;
use telegram_laravel::testing::__test_context;
use telegram_laravel::{ApiError, Bot, Telegram, TelegramServiceProvider};

fn noop(_: &mut Bot) {}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(noop)).create()
}

fn api(code: u64, description: &str) -> api::Error {
    api::Error::Api(ErrorResponse {
        ok: false,
        description: description.to_owned(),
        error_code: code,
        parameters: None,
    })
}

#[test]
fn blocked_is_unreachable() {
    let error = api(403, "Forbidden: bot was blocked by the user");

    assert!(error.is_blocked());
    assert!(error.is_unreachable());
    assert!(!error.is_chat_not_found());
    assert!(!error.is_rate_limited());
    assert_eq!(error.telegram_code(), Some(403));
    assert_eq!(
        error.telegram_description(),
        Some("Forbidden: bot was blocked by the user")
    );
}

#[test]
fn chat_not_found_is_unreachable() {
    let error = api(400, "Bad Request: chat not found");

    assert!(error.is_chat_not_found());
    assert!(error.is_unreachable());
    assert!(!error.is_blocked());
}

#[test]
fn any_403_is_unreachable() {
    assert!(api(403, "Forbidden: bot can't initiate conversation with a user").is_unreachable());
    assert!(!api(400, "Bad Request: message text is empty").is_unreachable());
}

#[test]
fn kicked_and_deactivated() {
    assert!(api(403, "Forbidden: bot was kicked from the group chat").is_kicked());
    assert!(api(403, "Forbidden: user is deactivated").is_deactivated());
    assert!(!api(403, "Forbidden: user is deactivated").is_blocked());
}

#[test]
fn descriptions_match_without_case() {
    assert!(api(403, "Forbidden: Bot was blocked by the user").is_blocked());
    assert!(api(400, "Bad Request: Chat Not Found").is_chat_not_found());
}

#[test]
fn descriptions_need_their_code() {
    assert!(!api(400, "bot was blocked by the user").is_blocked());
    assert!(!api(403, "Bad Request: chat not found").is_chat_not_found());
}

#[test]
fn not_modified_and_gone() {
    assert!(
        api(
            400,
            "Bad Request: message is not modified: specified new message content and reply markup are exactly the same"
        )
        .is_not_modified()
    );

    for description in [
        "Bad Request: message to edit not found",
        "Bad Request: message to delete not found",
        "Bad Request: message can't be edited",
        "Bad Request: message can't be deleted",
    ] {
        assert!(api(400, description).is_message_gone(), "{description}");
    }

    assert!(!api(400, "Bad Request: message is not modified").is_message_gone());
}

#[test]
fn retry_after_reads_parameters() {
    let error = api::Error::Api(ErrorResponse {
        ok: false,
        description: "Too Many Requests: retry after 7".to_owned(),
        error_code: 429,
        parameters: Some(ResponseParameters {
            migrate_to_chat_id: None,
            retry_after: Some(7),
        }),
    });

    assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));
    assert!(error.is_rate_limited());
    assert!(!error.is_unreachable());
    assert_eq!(api(429, "Too Many Requests").retry_after(), None);
}

#[test]
fn api_error_shows_the_description_and_keeps_the_source() {
    let error = ApiError::from(api(403, "Forbidden: bot was blocked by the user"));

    assert_eq!(error.to_string(), "Forbidden: bot was blocked by the user");
    assert!(error.is_blocked());
    assert!(matches!(error.inner(), api::Error::Api(_)));
    assert!(std::error::Error::source(&error).is_some());
}

#[test]
fn checks_survive_laravel_error() {
    let error = laravel::Error::from(ApiError::from(api(403, "Forbidden: bot was blocked by the user")));

    assert!(error.is_blocked());
    assert_eq!(error.telegram_code(), Some(403));
    assert_eq!(error.status(), 500);
    assert_eq!(error.to_string(), "Forbidden: bot was blocked by the user");
}

#[test]
fn raw_frankenstein_inside_laravel_error_is_checked() {
    assert!(laravel::Error::from(api(400, "Bad Request: chat not found")).is_chat_not_found());
}

#[test]
fn other_errors_are_not_telegram_refusals() {
    for error in [laravel::abort(404), laravel::Error::msg("something else broke")] {
        assert_eq!(error.telegram_code(), None);
        assert_eq!(error.telegram_description(), None);
        assert_eq!(error.retry_after(), None);
        assert!(!error.is_unreachable());
        assert!(!error.is_rate_limited());
    }
}

#[test]
fn transport_errors_are_not_telegram_refusals() {
    let error = api::Error::ReadFile(std::io::Error::other("gone"));

    assert_eq!(error.telegram_code(), None);
    assert!(!error.is_unreachable());
}

#[laravel::test(app = app)]
async fn package_errors_are_not_refusals(app: Application) {
    let telegram = app.resolve::<Telegram>().await;
    let params = SendMessageParams::builder().chat_id(42).text("hi").build();

    for error in [
        telegram.send_message(&params).await.unwrap_err(),
        telegram.bot("nope").send_message(&params).await.unwrap_err(),
    ] {
        assert_eq!(error.telegram_code(), None);
        assert!(!error.is_unreachable());
        assert!(!error.is_rate_limited());
    }

    let error = telegram.username().await.unwrap_err();
    assert_eq!(error.telegram_code(), None);
}

#[laravel::test(app = app)]
async fn reply_errors_keep_their_type(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");
    let update = json!({"update_id": 1, "message": {
        "message_id": 1,
        "date": 0,
        "chat": {"id": 42, "type": "private"},
        "from": {"id": 7, "is_bot": false, "first_name": "Ada"},
        "text": "hi",
    }});
    let ctx = __test_context("default", telegram.bot("default"), update);

    let error = ctx.reply("hi").await.unwrap_err();

    assert!(error.is_blocked());
    assert!(error.downcast_ref::<ApiError>().is_some());
    assert_eq!(error.status(), 500);
    assert_eq!(error.to_string(), "Forbidden: bot was blocked by the user");
}
