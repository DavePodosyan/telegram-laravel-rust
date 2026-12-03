mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::configure;
use telegram_laravel::testing::__skill_files;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{Bot, Context, TelegramServiceProvider};

const TOKEN: &str = "123456789:AAHdistinctiveTokenNeedle_xyz0123456789";
const SECRET: &str = "webhookSecretNeedle_0123456789";

async fn handler(_: Context) {}

fn routes(bot: &mut Bot) {
    bot.command("start", handler);
}

fn no_routes(_: &mut Bot) {}

/// A fresh, empty directory for one test's base path.
fn base_path() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "install-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    dir
}

fn in_temp_dir(provider: TelegramServiceProvider) -> laravel::foundation::ApplicationBuilder {
    configure(provider).with_env("APP_BASE_PATH", base_path().to_string_lossy())
}

fn app() -> Application {
    in_temp_dir(TelegramServiceProvider::routes(routes))
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .create()
}

fn unconfigured() -> Application {
    in_temp_dir(TelegramServiceProvider::routes(routes))
        .with_env("APP_ENV", "production")
        .create()
}

fn routeless() -> Application {
    in_temp_dir(TelegramServiceProvider::routes(no_routes))
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .create()
}

fn routeless_named_bot() -> Application {
    in_temp_dir(TelegramServiceProvider::routes(routes).bot("admin", no_routes))
        .with_env("TELEGRAM_TOKEN", TOKEN)
        .with_env("TELEGRAM_WEBHOOK_SECRET", SECRET)
        .with_env("TELEGRAM_ADMIN_TOKEN", TOKEN)
        .with_env("TELEGRAM_ADMIN_WEBHOOK_SECRET", SECRET)
        .create()
}

fn skill_dir(app: &Application) -> PathBuf {
    app.config().app.base_path.join(".agents/skills/telegram-laravel")
}

fn read(app: &Application, path: &str) -> String {
    std::fs::read_to_string(skill_dir(app).join(path)).unwrap()
}

fn embedded(path: &str) -> &'static str {
    __skill_files().iter().find(|(file, _)| *file == path).unwrap().1
}

#[laravel::test(app = app)]
async fn fresh_install_creates_both_files(app: Application) {
    let result = app.command("telegram:install").await;

    result
        .assert_successful()
        .assert_output_contains("created .agents/skills/telegram-laravel/SKILL.md")
        .assert_output_contains("created .agents/skills/telegram-laravel/scripts/docs-path.sh");
    assert_eq!(result.output().matches("created").count(), 2, "{}", result.output());

    for (path, contents) in __skill_files() {
        assert_eq!(read(&app, path), *contents, "{path}");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = std::fs::metadata(skill_dir(&app).join("scripts/docs-path.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[laravel::test(app = app)]
async fn second_run_is_unchanged(app: Application) {
    app.command("telegram:install").await.assert_successful();

    let result = app.command("telegram:install").await;

    result
        .assert_successful()
        .assert_output_contains("unchanged .agents/skills/telegram-laravel/SKILL.md")
        .assert_output_contains("unchanged .agents/skills/telegram-laravel/scripts/docs-path.sh")
        .assert_output_missing("created");
    assert_eq!(result.output().matches("unchanged").count(), 2, "{}", result.output());
}

#[laravel::test(app = app)]
async fn edited_script_blocks_then_force_replaces(app: Application) {
    app.command("telegram:install").await.assert_successful();
    let script = skill_dir(&app).join("scripts/docs-path.sh");
    std::fs::write(&script, "echo edited\n").unwrap();

    app.command("telegram:install")
        .await
        .assert_exit_code(1)
        .assert_output_contains("differs .agents/skills/telegram-laravel/scripts/docs-path.sh")
        .assert_error_output_contains("Pass --force to replace it.");
    assert_eq!(std::fs::read_to_string(&script).unwrap(), "echo edited\n");

    app.command("telegram:install --force")
        .await
        .assert_successful()
        .assert_output_contains("replaced .agents/skills/telegram-laravel/scripts/docs-path.sh")
        .assert_output_contains("unchanged .agents/skills/telegram-laravel/SKILL.md");
    assert_eq!(read(&app, "scripts/docs-path.sh"), embedded("scripts/docs-path.sh"));
}

#[laravel::test(app = app)]
async fn edited_skill_blocks_without_writing_anything(app: Application) {
    app.command("telegram:install").await.assert_successful();
    let script = skill_dir(&app).join("scripts/docs-path.sh");
    std::fs::write(skill_dir(&app).join("SKILL.md"), "my notes\n").unwrap();
    std::fs::remove_file(&script).unwrap();

    app.command("telegram:install")
        .await
        .assert_exit_code(1)
        .assert_output_contains("differs .agents/skills/telegram-laravel/SKILL.md")
        .assert_output_missing("created")
        .assert_output_missing("Run it with");

    assert!(!script.exists(), "the script was recreated");
    assert_eq!(read(&app, "SKILL.md"), "my notes\n");
}

#[laravel::test(app = unconfigured)]
async fn next_steps_for_missing_token_and_secret(app: Application) {
    app.command("telegram:install")
        .await
        .assert_successful()
        .assert_output_contains("Create a bot with @BotFather and set TELEGRAM_TOKEN in .env.")
        .assert_output_contains("Set TELEGRAM_WEBHOOK_SECRET in .env before using a webhook.")
        .assert_output_missing("Declare the bot's handlers")
        .assert_output_contains(
            "Run it with `laravel telegram:run`, or set a webhook with `laravel telegram:webhook:set` and the menu with `laravel telegram:commands:sync`.",
        );
}

#[laravel::test(app = app)]
async fn next_steps_never_print_values(app: Application) {
    let result = app.command("telegram:install").await;

    result
        .assert_successful()
        .assert_output_missing("@BotFather")
        .assert_output_missing("WEBHOOK_SECRET")
        .assert_output_contains("Run it with");

    for output in [result.output(), result.error_output()] {
        assert!(!output.contains(TOKEN), "{output}");
        assert!(!output.contains(SECRET), "{output}");
    }
}

#[laravel::test(app = routeless)]
async fn bot_without_routes_gets_a_hint(app: Application) {
    app.command("telegram:install")
        .await
        .assert_successful()
        .assert_output_contains("Declare the bot's handlers in src/routes/telegram.rs.");
}

#[laravel::test(app = routeless_named_bot)]
async fn named_bot_without_routes_gets_a_hint_naming_it(app: Application) {
    app.command("telegram:install")
        .await
        .assert_successful()
        .assert_output_contains("Declare the `admin` bot's handlers in the routes function it is registered with.")
        .assert_output_missing("src/routes/telegram.rs");
}
