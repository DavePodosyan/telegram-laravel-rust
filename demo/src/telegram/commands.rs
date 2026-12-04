use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

use super::greeter::Greeter;
use super::middleware::DemoUser;

pub async fn start(ctx: Context, greeter: Inject<Greeter>) -> laravel::Result<()> {
    let user = ctx.get::<DemoUser>()?;

    ctx.reply(format!(
        "{} Press the button to play ping-pong.",
        greeter.greet(&user.name)
    ))
    .keyboard(ping_button())
    .await?;

    Ok(())
}

pub async fn hello(ctx: Context, greeter: Inject<Greeter>) -> laravel::Result<()> {
    let user = ctx.get::<DemoUser>()?;

    ctx.reply(greeter.greet(&user.name)).await?;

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

pub async fn pong(ctx: Context, _: Ping) -> laravel::Result<()> {
    ctx.answer_callback().text("pong").await?;

    Ok(())
}

pub async fn help(ctx: Context) -> laravel::Result<()> {
    ctx.reply(
        "Commands:\n/start - say hello\n/echo <text> - repeat the text\n/ping - show the ping button\n/settings - change your settings\n/survey - answer two questions\n/burst - send 40 messages, paced to Telegram's limits\nOr just say hi.",
    )
    .await?;

    Ok(())
}

/// The Ping button's data, answered by [`pong`].
#[derive(Serialize, Deserialize)]
pub struct Ping;

impl CallbackData for Ping {
    const PREFIX: &'static str = "ping";
}

fn ping_button() -> Keyboard {
    Keyboard::new().row([Button::data("Ping", Ping)])
}
