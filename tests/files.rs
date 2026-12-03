mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use std::sync::Arc;

use telegram_laravel::testing::{__test_context, TelegramTestExt};
use telegram_laravel::{Bot, Context, FileKind, Telegram, TelegramServiceProvider};

fn noop(_: &mut Bot) {}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(noop)).create()
}

fn context(app: &Application, extra: Value) -> (Context, Arc<Telegram>) {
    let telegram = app.swap(Telegram::fake());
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
    let ctx = __test_context(
        "default",
        telegram.bot("default"),
        json!({"update_id": 1, "message": message}),
    );

    (ctx, telegram)
}

#[laravel::test(app = app)]
async fn file_picks_largest_photo(app: Application) {
    let (ctx, _) = context(
        &app,
        json!({"photo": [
            {"file_id": "small", "file_unique_id": "us", "width": 90, "height": 90, "file_size": 1000},
            {"file_id": "large", "file_unique_id": "ul", "width": 800, "height": 800, "file_size": 50000},
        ]}),
    );

    let file = ctx.file().unwrap();

    assert_eq!(file.id, "large");
    assert_eq!(file.unique_id, "ul");
    assert_eq!(file.size, Some(50000));
    assert_eq!(file.kind, FileKind::Photo);
}

#[laravel::test(app = app)]
async fn file_reads_document(app: Application) {
    let (ctx, _) = context(
        &app,
        json!({"document": {"file_id": "doc", "file_unique_id": "ud", "file_size": 12, "file_name": "a.txt"}}),
    );

    let file = ctx.file().unwrap();

    assert_eq!(file.id, "doc");
    assert_eq!(file.size, Some(12));
    assert_eq!(file.kind, FileKind::Document);
}

#[laravel::test(app = app)]
async fn no_file_is_none(app: Application) {
    let (ctx, _) = context(&app, json!({"text": "hi"}));

    assert!(ctx.file().is_none());
}

#[laravel::test(app = app)]
async fn download_returns_bytes(app: Application) {
    let (ctx, telegram) = context(&app, json!({"text": "hi"}));
    telegram.file("abc", b"hello".to_vec());

    assert_eq!(ctx.download("abc").await.unwrap(), b"hello");
    telegram.assert_sent_times("getFile", 1);
    telegram.assert_sent("getFile", |params| params["file_id"] == "abc");
}

#[laravel::test(app = app)]
async fn unknown_file_fails(app: Application) {
    let (ctx, _) = context(&app, json!({"text": "hi"}));

    let error = ctx.download("nope").await.unwrap_err().to_string();

    assert!(error.contains("invalid file_id"), "{error}");
}

#[laravel::test(app = app)]
async fn too_big_fails_before_fetching(app: Application) {
    let (ctx, telegram) = context(&app, json!({"text": "hi"}));
    telegram.respond(
        "getFile",
        json!({"file_id": "big", "file_unique_id": "u", "file_size": 21 * 1024 * 1024, "file_path": "files/big"}),
    );

    let error = ctx.download("big").await.unwrap_err().to_string();

    assert!(
        error.contains("The Telegram file `big` is 21 MB, over the Bot API's 20 MB download limit."),
        "{error}"
    );
}

#[laravel::test(app = app)]
async fn missing_download_path_says_to_download_again(app: Application) {
    let (ctx, telegram) = context(&app, json!({"text": "hi"}));
    telegram.respond(
        "getFile",
        json!({"file_id": "old", "file_unique_id": "u", "file_size": 5}),
    );

    let error = ctx.download("old").await.unwrap_err().to_string();

    assert!(
        error.contains("Telegram returned no download path for the file `old`. Its download link may have expired; download it again to get a new one."),
        "{error}"
    );
}

#[laravel::test(app = app)]
async fn file_reads_every_other_kind(app: Application) {
    let media = json!({"file_id": "f", "file_unique_id": "u", "file_size": 9, "width": 1, "height": 1,
        "duration": 1, "length": 1, "performer": "p", "type": "regular", "is_animated": false, "is_video": false});
    let cases = [
        ("video", FileKind::Video),
        ("audio", FileKind::Audio),
        ("voice", FileKind::Voice),
        ("video_note", FileKind::VideoNote),
        ("animation", FileKind::Animation),
        ("sticker", FileKind::Sticker),
    ];

    for (field, kind) in cases {
        let (ctx, _) = context(&app, json!({ field: media }));

        let file = ctx.file().unwrap_or_else(|| panic!("no file for {field}"));

        assert_eq!(
            (file.id.as_str(), file.unique_id.as_str(), file.size, file.kind),
            ("f", "u", Some(9), kind)
        );
    }
}

async fn receive(ctx: Context) -> laravel::Result<()> {
    if let Some(file) = ctx.file() {
        let bytes = ctx.download(&file.id).await?;
        ctx.reply(format!("Got {} bytes.", bytes.len())).await?;
    }

    Ok(())
}

fn receiving() -> Application {
    configure(TelegramServiceProvider::routes(|bot| {
        bot.fallback(receive);
    }))
    .create()
}

#[laravel::test(app = receiving)]
async fn photos_are_downloaded(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.file("photo-1", b"hello".to_vec());

    app.telegram()
        .update(json!({
            "message": {
                "message_id": 1,
                "date": 1_700_000_000,
                "chat": {"id": 1001, "type": "private"},
                "from": {"id": 1001, "is_bot": false, "first_name": "Test"},
                "photo": [{"file_id": "photo-1", "file_unique_id": "u1", "width": 90, "height": 90}],
            }
        }))
        .await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Got 5 bytes.");
}
