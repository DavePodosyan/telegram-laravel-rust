use telegram_laravel::prelude::*;

use crate::telegram::{commands, middleware::remember_user};

pub fn routes(bot: &mut Bot) {
    bot.middleware(remember_user);

    bot.command("start", commands::start);
    bot.command("echo", commands::echo);
    bot.command("ping", commands::ping);
    bot.callback("demo:ping", commands::pong);

    bot.fallback(commands::help);
}
