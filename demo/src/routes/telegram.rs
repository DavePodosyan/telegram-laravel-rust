use telegram_laravel::FileKind;
use telegram_laravel::prelude::*;

use crate::telegram::{
    burst::burst, commands, files, inline, middleware::remember_user, settings::Settings, shop, survey::Survey,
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
    bot.command("photo", files::photo).description("Send a captioned photo");
    bot.command("menu", commands::menu).description("Show a reply keyboard");
    bot.command("burst", burst)
        .description("Send 40 messages, paced to Telegram's limits");
    bot.command("buy", shop::buy).description("Buy a test item for 1 Star");
    bot.command("refund", shop::refund)
        .description("Refund your last purchase");
    bot.command("paysupport", shop::paysupport)
        .description("Help with a purchase");
    bot.text("⚙️ Settings", open::<Settings>);
    bot.text("❓ Help", commands::help);
    bot.text("Hide", commands::hide_menu);
    bot.membership(commands::membership);
    bot.inline_query(inline::search);
    bot.pre_checkout(shop::approve);
    bot.paid(shop::paid);
    bot.message(files::received).when(|ctx| {
        ctx.file()
            .is_some_and(|file| matches!(file.kind, FileKind::Photo | FileKind::Document))
    });
    bot.callback_data(commands::pong);
    bot.message(commands::hello)
        .when(|ctx| ctx.text().is_some_and(|text| text.trim().eq_ignore_ascii_case("hi")));

    // Only typed messages: service messages such as "added/removed the bot" get no help text.
    bot.fallback(commands::help).when(|ctx| ctx.text().is_some());
}
