//! Keep this the only test in the file, so it runs in its own process. tracing caches whether an
//! event is enabled for the whole process, and a test on another thread that logs the same event
//! first, without a subscriber, can disable it here.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::configure;
use laravel::testing::prelude::*;
use serde_json::json;

use telegram_laravel::{Telegram, TelegramServiceProvider};

fn app() -> Application {
    configure(TelegramServiceProvider::routes(|_| {})).create()
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn unreadable_updates_log_the_reason(app: Application) {
    app.swap(Telegram::fake());
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    app.post("/api/telegram/default/webhook")
        .header("x-telegram-bot-api-secret-token", "telegram-laravel-testing-secret")
        .json(json!({"update_id": 5, "a_future_kind": {"x": 1}}))
        .await
        .assert_status(200);

    let logs = logs.text();
    assert!(logs.contains("Ignoring a Telegram update"), "{logs}");
    assert!(logs.contains("update_id=5"), "{logs}");
    assert!(logs.contains("error=no variant of enum UpdateContent"), "{logs}");
}
