mod common;

use common::configure;
use laravel::testing::prelude::*;
use serde_json::json;

use std::path::PathBuf;

use telegram_laravel::testing::TelegramTestExt;
use telegram_laravel::{Bot, Button, Context, Keyboard, Telegram, TelegramServiceProvider};

async fn photo_by_url(ctx: Context) -> laravel::Result<()> {
    let url = String::from("https://example.com/cat.jpg");
    ctx.reply_photo(&url).await?;

    Ok(())
}

async fn report(ctx: Context) -> laravel::Result<()> {
    let path = PathBuf::from("report.pdf");
    ctx.reply_document(&path)
        .caption("Report")
        .html()
        .keyboard(Keyboard::new().row([Button::raw("Open", "open")]))
        .await?;

    Ok(())
}

async fn resend(ctx: Context) -> laravel::Result<()> {
    ctx.reply_document(ctx.file().unwrap()).await?;

    Ok(())
}

async fn kinds(ctx: Context) -> laravel::Result<()> {
    ctx.reply_video("v").await?;
    ctx.reply_audio("a").await?;
    ctx.reply_voice("o").await?;
    ctx.reply_animation("n").silent().await?;

    Ok(())
}

fn routes(bot: &mut Bot) {
    bot.command("photo", photo_by_url);
    bot.command("report", report);
    bot.command("kinds", kinds);
    bot.message(resend);
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes)).create()
}

#[laravel::test(app = app)]
async fn reply_photo_by_url(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/photo").await;

    telegram.assert_sent("sendPhoto", |p| {
        p["photo"] == "https://example.com/cat.jpg" && p["chat_id"] == 1001
    });
}

#[laravel::test(app = app)]
async fn reply_document_from_path_with_caption_and_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/report").await;

    telegram.assert_sent("sendDocument", |p| {
        p["document"]["path"] == "report.pdf"
            && p["caption"] == "Report"
            && p["parse_mode"] == "HTML"
            && p["reply_markup"].is_object()
    });
}

#[laravel::test(app = app)]
async fn resend_a_received_file(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram()
        .update(json!({"update_id": 1, "message": {
            "message_id": 1, "date": 0,
            "chat": {"id": 1001, "type": "private"},
            "from": {"id": 7, "is_bot": false, "first_name": "Ada"},
            "document": {"file_id": "doc-1", "file_unique_id": "u1"},
        }}))
        .await;

    telegram.assert_sent("sendDocument", |p| p["document"] == "doc-1");
}

#[laravel::test(app = app)]
async fn each_kind_uses_its_method(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/kinds").await;

    telegram.assert_sent("sendVideo", |p| p["video"] == "v");
    telegram.assert_sent("sendAudio", |p| p["audio"] == "a");
    telegram.assert_sent("sendVoice", |p| p["voice"] == "o");
    telegram.assert_sent("sendAnimation", |p| {
        p["animation"] == "n" && p["disable_notification"] == true
    });
}

#[laravel::test(app = app)]
async fn client_photo_outside_handlers(app: Application) {
    let telegram = app.swap(Telegram::fake());

    telegram.bot("default").photo(42, "id123").await.unwrap();

    telegram.assert_sent("sendPhoto", |p| p["chat_id"] == 42 && p["photo"] == "id123");
}
