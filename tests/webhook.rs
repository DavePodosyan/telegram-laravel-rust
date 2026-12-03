use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use telegram_laravel::TelegramServiceProvider;

const SECRET: &str = "test-secret";

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("TELEGRAM_WEBHOOK_SECRET", SECRET)])
        .with_providers(|providers| {
            providers.add(TelegramServiceProvider);
        })
}

fn create() -> Application {
    configure().create()
}

fn update() -> Value {
    json!({
        "update_id": 1,
        "message": {
            "message_id": 7,
            "date": 1_700_000_000,
            "chat": { "id": 42, "type": "private", "first_name": "Ani" },
            "from": { "id": 42, "is_bot": false, "first_name": "Ani" },
            "text": "/start"
        }
    })
}

#[laravel::test(app = create)]
async fn updates_with_the_right_secret_are_accepted(app: Application) {
    app.post("/api/telegram/webhook")
        .header("x-telegram-bot-api-secret-token", SECRET)
        .json(update())
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn updates_without_the_secret_are_rejected(app: Application) {
    app.post("/api/telegram/webhook")
        .json(update())
        .await
        .assert_forbidden();
}

#[laravel::test(app = create)]
async fn updates_with_a_wrong_secret_are_rejected(app: Application) {
    app.post("/api/telegram/webhook")
        .header("x-telegram-bot-api-secret-token", "wrong-secret")
        .json(update())
        .await
        .assert_forbidden();
}

#[laravel::test]
async fn updates_are_rejected_when_no_secret_is_configured() {
    configure()
        .with_envs([("TELEGRAM_WEBHOOK_SECRET", "")])
        .create()
        .post("/api/telegram/webhook")
        .header("x-telegram-bot-api-secret-token", "")
        .json(update())
        .await
        .assert_forbidden();
}
