use telegram_laravel::FileKind;
use telegram_laravel::prelude::*;

use crate::telegram::{
    burst::burst,
    commands, files,
    middleware::remember_user,
    settings::Settings,
    shop::{self, Purchase},
    survey::Survey,
};

pub fn routes(bot: &mut Bot) {
    bot.middleware(remember_user);

    bot.conversation::<Survey>();
    bot.menu::<Settings>();

    bot.command("start", commands::start).description("Say hello");
    bot.command("echo", commands::echo)
        .description("Repeat the text after the command");
    bot.command("ping", commands::ping).description("Show the ping button");
    bot.command("settings", open::<Settings>)
        .description("Change your settings");
    bot.command("survey", start::<Survey>)
        .description("Answer two questions");
    bot.command("burst", burst)
        .description("Send 40 messages, paced to Telegram's limits");
    bot.command("buy", shop::buy).description("Buy a test item for 1 Star");
    bot.command("refund", shop::refund)
        .description("Refund your last purchase");
    bot.command("paysupport", shop::paysupport)
        .description("Help with a purchase");
    bot.pre_checkout::<Purchase, _>(shop::approve);
    bot.paid::<Purchase, _>(shop::paid);
    bot.message(files::received).when(|ctx| {
        ctx.file()
            .is_some_and(|file| matches!(file.kind, FileKind::Photo | FileKind::Document))
    });
    bot.callback_data::<commands::Ping, _>(commands::pong);
    bot.message(commands::hello)
        .when(|ctx| ctx.text().is_some_and(|text| text.trim().eq_ignore_ascii_case("hi")));

    bot.fallback(commands::help).when(|ctx| ctx.message().is_some());
}
