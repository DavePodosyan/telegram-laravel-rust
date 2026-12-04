mod common;

use common::configure;
use laravel::testing::prelude::*;

use telegram_laravel::testing::TelegramTestExt;
use telegram_laravel::{
    Bot, Context, Conversation, Ended, Flow, KeyButton, ReplyKeyboard, Telegram, TelegramServiceProvider,
};

async fn menu(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Menu")
        .keyboard(
            ReplyKeyboard::new()
                .row(["⚙️ Settings", "❓ Help"])
                .resize()
                .placeholder("Pick"),
        )
        .await?;

    Ok(())
}

async fn share(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Share")
        .keyboard(ReplyKeyboard::new().row([KeyButton::contact("Phone"), KeyButton::location("Where")]))
        .await?;

    Ok(())
}

async fn hide(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Bye").keyboard(ReplyKeyboard::remove()).await?;

    Ok(())
}

async fn settings(ctx: Context) -> laravel::Result<()> {
    ctx.reply("settings").await?;

    Ok(())
}

async fn help(ctx: Context) -> laravel::Result<()> {
    ctx.reply("help").await?;

    Ok(())
}

async fn catch(ctx: Context) -> laravel::Result<()> {
    ctx.reply("catch").await?;

    Ok(())
}

async fn admin_help(ctx: Context) -> laravel::Result<()> {
    ctx.reply("admin help").await?;

    Ok(())
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Ask;

impl Conversation for Ask {
    const NAME: &'static str = "ask";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("Question?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("answered").await?;

        Ok(Flow::Wait)
    }

    async fn ended(&mut self, ctx: Context, how: Ended) -> laravel::Result<()> {
        ctx.reply(format!("ended: {how:?}")).await?;

        Ok(())
    }
}

fn routes(bot: &mut Bot) {
    bot.command("menu", menu);
    bot.command("share", share);
    bot.command("hide", hide);
    bot.conversation::<Ask>();
    bot.command("ask", telegram_laravel::start::<Ask>);
    bot.text("⚙️ Settings", settings);
}

fn catch_routes(bot: &mut Bot) {
    bot.message(catch);
    bot.text("Help", help);
}

fn duplicate_routes(bot: &mut Bot) {
    bot.text("Help", admin_help)
        .when(|ctx| ctx.from().is_ok_and(|user| user.id == 1));
    bot.text("Help", help);
}

fn conversation_routes(bot: &mut Bot) {
    routes(bot);
    bot.text("Help", help);
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes)).create()
}

fn catch_app() -> Application {
    configure(TelegramServiceProvider::routes(catch_routes)).create()
}

fn duplicate_app() -> Application {
    configure(TelegramServiceProvider::routes(duplicate_routes)).create()
}

fn conversation_app() -> Application {
    configure(TelegramServiceProvider::routes(conversation_routes)).create()
}

#[laravel::test(app = app)]
async fn reply_keyboard_markup_is_sent(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/menu").await;

    telegram.assert_sent("sendMessage", |p| {
        p["reply_markup"]["keyboard"][0][0]["text"] == "⚙️ Settings"
            && p["reply_markup"]["keyboard"][0][1]["text"] == "❓ Help"
            && p["reply_markup"]["resize_keyboard"] == true
            && p["reply_markup"]["input_field_placeholder"] == "Pick"
    });
}

#[laravel::test(app = app)]
async fn contact_and_location_buttons(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/share").await;

    telegram.assert_sent("sendMessage", |p| {
        p["reply_markup"]["keyboard"][0][0]["request_contact"] == true
            && p["reply_markup"]["keyboard"][0][1]["request_location"] == true
    });
}

#[laravel::test(app = app)]
async fn remove_keyboard(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/hide").await;

    telegram.assert_sent("sendMessage", |p| p["reply_markup"]["remove_keyboard"] == true);
}

#[laravel::test(app = app)]
async fn text_route_matches_exact_text(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("⚙️ Settings").await;
    telegram.assert_sent_times("sendMessage", 1);

    app.telegram().text("⚙️ settings").await;
    app.telegram().text("Settings please").await;
    telegram.assert_sent_times("sendMessage", 1);
}

#[laravel::test(app = app)]
async fn text_route_trims(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text(" ⚙️ Settings ").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "settings");
}

#[laravel::test(app = catch_app)]
async fn message_route_skips_claimed_text(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("Help").await;
    app.telegram().text("hello").await;

    telegram.assert_sent_times("sendMessage", 2);
    telegram.assert_sent("sendMessage", |p| p["text"] == "help");
    telegram.assert_sent("sendMessage", |p| p["text"] == "catch");
}

#[laravel::test(app = conversation_app)]
async fn text_route_interrupts_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/ask").await;
    app.telegram().text("Help").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "ended: Interrupted");
    telegram.assert_sent("sendMessage", |p| p["text"] == "help");
}

#[laravel::test(app = duplicate_app)]
async fn duplicate_text_routes_first_matching_wins(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().from(1).text("Help").await;
    app.telegram().from(2).text("Help").await;

    telegram.assert_sent_times("sendMessage", 2);
    telegram.assert_sent("sendMessage", |p| p["text"] == "admin help");
    telegram.assert_sent("sendMessage", |p| p["text"] == "help");
}

fn empty_text_routes(bot: &mut Bot) {
    bot.text("  ", help);
}

fn empty_text_app() -> Application {
    configure(TelegramServiceProvider::routes(empty_text_routes)).create()
}

#[laravel::test(app = empty_text_app)]
#[should_panic(expected = "bot.text(")]
async fn empty_text_route_panics(_app: Application) {}
