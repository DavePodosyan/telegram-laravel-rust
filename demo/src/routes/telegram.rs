use telegram_laravel::prelude::*;

use crate::telegram::{commands, middleware::remember_user, settings::Settings, survey::Survey};

pub fn routes(bot: &mut Bot) {
    bot.middleware(remember_user);

    bot.conversation::<Survey>();
    bot.menu::<Settings>();

    bot.command("start", commands::start);
    bot.command("echo", commands::echo);
    bot.command("ping", commands::ping);
    bot.command("settings", open::<Settings>);
    bot.command("survey", start::<Survey>);
    bot.callback_data::<commands::Ping, _>(commands::pong);
    bot.message(commands::hello)
        .when(|ctx| ctx.text().is_some_and(|text| text.trim().eq_ignore_ascii_case("hi")));

    bot.fallback(commands::help).when(|ctx| ctx.message().is_some());
}
