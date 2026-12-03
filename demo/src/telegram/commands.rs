use telegram_laravel::Context;
use telegram_laravel::api::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use super::middleware::DemoUser;

pub async fn start(ctx: Context) -> laravel::Result<()> {
    let user = ctx.get::<DemoUser>()?;

    ctx.reply(format!("Hello, {}! Press the button to play ping-pong.", user.name))
        .keyboard(ping_button())
        .await?;

    Ok(())
}

pub async fn echo(ctx: Context) -> laravel::Result<()> {
    let text = ctx.command_args().unwrap_or("Usage: /echo <text>");

    ctx.reply(text).await?;

    Ok(())
}

pub async fn ping(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Ping?").keyboard(ping_button()).await?;

    Ok(())
}

pub async fn pong(ctx: Context) -> laravel::Result<()> {
    ctx.answer_callback().text("pong").await?;

    Ok(())
}

pub async fn help(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Commands:\n/start - say hello\n/echo <text> - repeat the text\n/ping - show the ping button")
        .await?;

    Ok(())
}

fn ping_button() -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::builder()
        .inline_keyboard(vec![vec![
            InlineKeyboardButton::builder()
                .text("Ping")
                .callback_data("demo:ping")
                .build(),
        ]])
        .build()
}
