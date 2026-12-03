mod common;

use common::configure;
use laravel::testing::prelude::*;

use telegram_laravel::{Bot, Telegram, TelegramConfig, TelegramServiceProvider};

fn noop(_: &mut Bot) {}

async fn booted(provider: TelegramServiceProvider, envs: &[(&str, &str)]) -> Application {
    let app = configure(provider).with_envs(envs.iter().copied()).create();
    app.boot().await.expect("the application should boot");
    app
}

#[laravel::test]
async fn default_bot_reads_unprefixed_variables() {
    let app = booted(
        TelegramServiceProvider::routes(noop),
        &[
            ("TELEGRAM_TOKEN", "t1"),
            ("TELEGRAM_WEBHOOK_SECRET", "s1"),
            ("TELEGRAM_USERNAME", "my_bot"),
        ],
    )
    .await;

    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert_eq!(bot.token(), Some("t1"));
    assert_eq!(bot.webhook_secret(), Some("s1"));
    assert_eq!(bot.username(), Some("my_bot"));
}

#[laravel::test]
async fn named_bots_read_prefixed_variables() {
    let app = booted(
        TelegramServiceProvider::new().bot("admin", noop),
        &[("TELEGRAM_ADMIN_TOKEN", "t2"), ("TELEGRAM_TOKEN", "other")],
    )
    .await;

    let config = app.config().section::<TelegramConfig>();

    assert_eq!(config.bot("admin").unwrap().token(), Some("t2"));
    assert!(config.bot("default").is_none());
}

#[laravel::test]
async fn empty_values_count_as_missing() {
    let app = booted(TelegramServiceProvider::routes(noop), &[("TELEGRAM_TOKEN", "")]).await;

    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert_eq!(bot.token(), None);
}

const TOKEN: &str = "123456789:AAHdistinctiveTokenNeedle_xyz";
const SECRET: &str = "distinctive-webhook-secret-needle";

#[laravel::test]
async fn debug_output_redacts_the_token_and_webhook_secret() {
    let app = booted(
        TelegramServiceProvider::routes(noop),
        &[("TELEGRAM_TOKEN", TOKEN), ("TELEGRAM_WEBHOOK_SECRET", SECRET)],
    )
    .await;

    let config = app.config().section::<TelegramConfig>();
    let debug = format!("{:?} {:?} {:#?}", config.bot("default").unwrap(), config, config);

    assert!(debug.contains(r#"token: Some("[redacted]")"#), "{debug}");
    assert!(debug.contains(r#"webhook_secret: Some("[redacted]")"#), "{debug}");
    assert!(!debug.contains(TOKEN), "{debug}");
    assert!(!debug.contains("distinctiveTokenNeedle"), "{debug}");
    assert!(!debug.contains(SECRET), "{debug}");
}

#[laravel::test]
async fn testing_environment_gets_a_webhook_secret() {
    let app = booted(TelegramServiceProvider::routes(noop), &[("APP_ENV", "testing")]).await;

    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert!(bot.webhook_secret().is_some());
}

#[laravel::test]
async fn invalid_bot_names_fail_at_boot() {
    let error = configure(TelegramServiceProvider::new().bot("Admin", noop))
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();

    assert!(error.contains("Admin") && error.contains("lowercase"), "{error}");
}

#[laravel::test]
async fn duplicate_bot_names_fail_at_boot() {
    let error = configure(TelegramServiceProvider::new().bot("admin", noop).bot("admin", noop))
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();

    assert!(error.contains("registered twice"), "{error}");
}

#[laravel::test]
async fn a_missing_token_is_not_a_boot_error() {
    configure(TelegramServiceProvider::routes(noop))
        .create()
        .boot()
        .await
        .expect("a missing token should not stop boot");
}

#[laravel::test]
async fn username_may_be_written_with_a_leading_at_sign() {
    let app = booted(
        TelegramServiceProvider::routes(noop),
        &[("TELEGRAM_USERNAME", "@my_bot")],
    )
    .await;

    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert_eq!(bot.username(), Some("my_bot"));
}

#[laravel::test]
async fn a_lone_at_sign_is_not_a_username() {
    let app = booted(TelegramServiceProvider::routes(noop), &[("TELEGRAM_USERNAME", "@")]).await;

    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert_eq!(bot.username(), None);
}

fn overridden() -> Application {
    configure(TelegramServiceProvider::new().bot("admin", noop))
        .with_env("TELEGRAM_ADMIN_USERNAME", "from_env_bot")
        .with_config(|config, _env| {
            let telegram = config.section_mut::<TelegramConfig>();

            if let Some(admin) = telegram.bots.iter_mut().find(|bot| bot.name == "admin") {
                admin.username = Some("acme_admin_bot".to_owned());
                admin.webhook_secret = Some("from-code".to_owned());
            }
        })
        .create()
}

#[laravel::test(app = overridden)]
async fn with_config_overrides_a_bots_settings(app: Application) {
    let telegram = app.swap(Telegram::fake());

    assert_eq!(telegram.bot("admin").username().await.unwrap(), "acme_admin_bot");
    assert_eq!(
        app.config()
            .section::<TelegramConfig>()
            .bot("admin")
            .unwrap()
            .webhook_secret(),
        Some("from-code")
    );
}

#[laravel::test]
async fn pacing_reads_the_usual_false_spellings() {
    for off in ["false", "0", "no", "off", "FALSE"] {
        let app = booted(TelegramServiceProvider::routes(noop), &[("TELEGRAM_PACING", off)]).await;

        assert!(
            !app.config().section::<TelegramConfig>().bot("default").unwrap().pacing,
            "{off}"
        );
    }
}

#[laravel::test]
async fn pacing_and_max_wait_default_to_on_and_ten_seconds() {
    let app = booted(TelegramServiceProvider::routes(noop), &[]).await;
    let bot = app.config().section::<TelegramConfig>().bot("default").unwrap();

    assert!(bot.pacing);
    assert_eq!(bot.max_wait, std::time::Duration::from_secs(10));
}

#[laravel::test]
async fn unreadable_pacing_values_stop_the_application() {
    let app = configure(TelegramServiceProvider::routes(noop))
        .with_envs([("TELEGRAM_PACING", "nope"), ("TELEGRAM_MAX_WAIT", "soon")])
        .try_create();

    let problems = app.unwrap_err().to_string();

    assert!(problems.contains("TELEGRAM_PACING"), "{problems}");
    assert!(problems.contains("TELEGRAM_MAX_WAIT"), "{problems}");
}
