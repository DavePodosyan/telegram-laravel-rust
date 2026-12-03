mod common;

use common::configure;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, TelegramServiceProvider};

const TOKEN: &str = "123456789:AAHdistinctiveTokenNeedle_xyz0123456789";

async fn handler(_: Context) {}

fn described(bot: &mut Bot) {
    bot.command("start", handler).description("Start the bot");
    bot.command("secret", handler);
    bot.command("help", handler).description("Show help");
}

fn undescribed(bot: &mut Bot) {
    bot.command("secret", handler);
}

fn uppercase(bot: &mut Bot) {
    bot.command("Start", handler).description("Start the bot");
}

fn long_description(bot: &mut Bot) {
    bot.command("start", handler).description(&"x".repeat(257));
}

fn too_many(bot: &mut Bot) {
    for index in 0..101 {
        bot.command(&format!("cmd{index}"), handler).description("A command");
    }
}

fn admin_commands(bot: &mut Bot) {
    bot.command("ban", handler).description("Ban someone");
}

fn app_with(routes: fn(&mut Bot)) -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .create()
}

fn app() -> Application {
    app_with(described)
}

fn empty() -> Application {
    app_with(undescribed)
}

fn bad_name() -> Application {
    app_with(uppercase)
}

fn bad_description() -> Application {
    app_with(long_description)
}

fn crowded() -> Application {
    app_with(too_many)
}

fn two_bots() -> Application {
    configure(TelegramServiceProvider::routes(described).bot("admin", admin_commands))
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env(
            "TELEGRAM_ADMIN_TOKEN",
            "987654321:AAHadminTokenNeedle_abcdefghijklmnopqrs",
        )
        .create()
}

#[laravel::test(app = app)]
async fn sync_sends_described_commands_in_order(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_successful()
        .assert_output_contains("/start - Start the bot")
        .assert_output_contains("/help - Show help");

    telegram.assert_sent("setMyCommands", |p| {
        p["commands"]
            == serde_json::json!([
                {"command": "start", "description": "Start the bot"},
                {"command": "help", "description": "Show help"},
            ])
    });
    telegram.assert_sent_times("setMyCommands", 1);
}

#[laravel::test(app = app)]
async fn dry_run_sends_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync --dry-run")
        .await
        .assert_successful()
        .assert_output_contains("/start - Start the bot");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = empty)]
async fn no_descriptions_clears_the_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_successful()
        .assert_error_output_contains("menu is now empty");

    telegram.assert_sent("deleteMyCommands", |_| true);
    telegram.assert_not_sent("setMyCommands");
}

#[laravel::test(app = bad_name)]
async fn an_invalid_name_fails_with_a_hint(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`Start`")
        .assert_error_output_contains("lowercase");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = bad_description)]
async fn a_long_description_fails_with_a_hint(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`start`")
        .assert_error_output_contains("256");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = crowded)]
async fn too_many_commands_fail_with_a_hint(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("101")
        .assert_error_output_contains("100");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = two_bots)]
async fn all_syncs_every_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync --all").await.assert_successful();

    telegram
        .bot("default")
        .assert_sent("setMyCommands", |p| p["commands"].as_array().unwrap().len() == 2);
    telegram
        .bot("admin")
        .assert_sent("setMyCommands", |p| p["commands"][0]["command"] == "ban");
}

#[laravel::test(app = two_bots)]
async fn an_unknown_bot_lists_the_registered_ones(app: Application) {
    app.command("telegram:commands:sync nope")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("No Telegram bot named `nope`")
        .assert_error_output_contains("admin, default");
}

#[laravel::test(app = app)]
async fn a_telegram_failure_exits_1(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("setMyCommands", 401, "Unauthorized");

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Unauthorized");
}

fn message_description(bot: &mut Bot) {
    bot.message(handler).description("Nope");
}

fn message_description_app() -> Application {
    app_with(message_description)
}

#[laravel::test(app = message_description_app)]
#[should_panic(expected = "only command routes have descriptions")]
async fn description_on_a_message_route_panics(_app: Application) {}
