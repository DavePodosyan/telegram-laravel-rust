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

fn duplicated_once(bot: &mut Bot) {
    bot.command("start", handler).when(|_| false);
    bot.command("start", handler).description("Start the bot");
    bot.command("help", handler).description("Show help");
}

fn duplicated_twice(bot: &mut Bot) {
    bot.command("start", handler).when(|_| false).description("One");
    bot.command("start", handler).description("Two");
}

fn limits(bot: &mut Bot) {
    for index in 0..100 {
        bot.command(&format!("c{index}"), handler).description("A command");
    }
}

fn name_limit(bot: &mut Bot) {
    bot.command(&"a".repeat(32), handler).description("Fits");
}

fn name_too_long(bot: &mut Bot) {
    bot.command(&"a".repeat(33), handler).description("Too long a name");
}

fn description_limit(bot: &mut Bot) {
    bot.command("plain", handler).description(&"x".repeat(256));
    bot.command("accents", handler).description(&"é".repeat(256));
}

fn blank_description(bot: &mut Bot) {
    bot.command("start", handler).description("   ");
}

fn no_bots() -> Application {
    configure(TelegramServiceProvider::new()).create()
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

fn duplicate_once_app() -> Application {
    app_with(duplicated_once)
}

fn duplicate_twice_app() -> Application {
    app_with(duplicated_twice)
}

fn limits_app() -> Application {
    app_with(limits)
}

fn name_limit_app() -> Application {
    app_with(name_limit)
}

fn name_too_long_app() -> Application {
    app_with(name_too_long)
}

fn description_limit_app() -> Application {
    app_with(description_limit)
}

fn blank_app() -> Application {
    app_with(blank_description)
}

#[laravel::test(app = duplicate_once_app)]
async fn a_repeated_command_is_listed_once(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync").await.assert_successful();

    telegram.assert_sent("setMyCommands", |p| {
        p["commands"]
            == serde_json::json!([
                {"command": "start", "description": "Start the bot"},
                {"command": "help", "description": "Show help"},
            ])
    });
}

#[laravel::test(app = duplicate_twice_app)]
async fn a_command_described_twice_fails_with_a_hint(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`/start` has a description on more than one route; keep it on one.");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = limits_app)]
async fn exactly_100_commands_pass(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync").await.assert_successful();

    telegram.assert_sent("setMyCommands", |p| p["commands"].as_array().unwrap().len() == 100);
}

#[laravel::test(app = name_limit_app)]
async fn a_32_character_name_passes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync").await.assert_successful();

    telegram.assert_sent_times("setMyCommands", 1);
}

#[laravel::test(app = name_too_long_app)]
async fn a_33_character_name_fails(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync").await.assert_exit_code(1);

    telegram.assert_nothing_sent();
}

#[laravel::test(app = description_limit_app)]
async fn descriptions_of_256_characters_pass(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync").await.assert_successful();

    telegram.assert_sent_times("setMyCommands", 1);
}

#[laravel::test(app = blank_app)]
async fn a_blank_description_fails(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`start`")
        .assert_error_output_contains("the description of `start` is blank")
        .assert_error_output_missing("characters. Telegram wants");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = no_bots)]
async fn all_with_no_bots_says_so(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.command("telegram:commands:sync --all")
        .await
        .assert_successful()
        .assert_error_output_contains("No Telegram bots are registered");

    telegram.assert_nothing_sent();
}

#[laravel::test(app = two_bots)]
async fn one_failing_bot_does_not_stop_the_others(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.bot("admin").fail("setMyCommands", 400, "Bad Request");

    app.command("telegram:commands:sync --all")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("`admin`");

    telegram.bot("default").assert_sent("setMyCommands", |_| true);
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
    telegram.fail("setMyCommands", 401, &format!("Unauthorized {TOKEN}"));

    app.command("telegram:commands:sync")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Unauthorized")
        .assert_error_output_missing(TOKEN)
        .assert_output_missing(TOKEN);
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
