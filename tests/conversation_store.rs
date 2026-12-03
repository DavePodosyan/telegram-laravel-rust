mod common;

use std::time::Duration;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::json;
use telegram_laravel::testing::__conversation::{ConversationKey, Saved, delete, load, save};
use telegram_laravel::{Bot, TelegramServiceProvider};

fn noop(_: &mut Bot) {}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(noop)).create()
}

fn saved() -> Saved {
    Saved {
        name: "signup".to_owned(),
        state: json!({"step": "Name"}),
    }
}

#[laravel::test(app = app)]
async fn saved_state_round_trips(_app: Application) {
    let key = ConversationKey::new("default", 1, 0, 1);

    assert_eq!(load(&key).await.unwrap(), None);

    save(&key, &saved(), Duration::from_secs(60)).await.unwrap();
    assert_eq!(load(&key).await.unwrap(), Some(saved()));

    delete(&key).await.unwrap();
    assert_eq!(load(&key).await.unwrap(), None);
}

#[laravel::test(app = app)]
async fn saved_state_expires_after_timeout(app: Application) {
    let key = ConversationKey::new("default", 1, 0, 1);

    save(&key, &saved(), Duration::from_secs(60)).await.unwrap();
    app.travel(61.seconds());

    assert_eq!(load(&key).await.unwrap(), None);
}

#[test]
fn keys_include_bot_chat_topic_and_user() {
    let key = ConversationKey::new("default", -100, 7, 42);

    assert_eq!(key.cache_key(), "telegram:conversation:default:-100:7:42");
    assert!(key.lock_name().ends_with(":lock"));
}
