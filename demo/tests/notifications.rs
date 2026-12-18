use app::telegram::commands::Ping;
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn announcement_reaches_the_chat_with_a_ping_button(app: Application) {
    let telegram = app.swap(Telegram::fake());

    let result = app.command("demo:announce 42 \"New release\"").await;

    result.assert_successful();
    telegram.assert_sent("sendMessage", |p| {
        p["chat_id"] == 42
            && p["text"] == "New release"
            && p["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "ping"
    });

    app.telegram().tap(Ping).await;

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "pong");
}
