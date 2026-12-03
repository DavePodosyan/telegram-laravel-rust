# Multiple bots

Each bot is registered with a name and a function that declares its handlers:

```rust
providers.add(
    TelegramServiceProvider::new()
        .bot("default", routes::telegram::routes)
        .bot("admin", routes::admin_bot::routes),
);
```

`TelegramServiceProvider::routes(f)` is shorthand for `TelegramServiceProvider::new().bot("default", f)`.

Bot names use lowercase ASCII letters, digits and `_`. Registering an invalid or duplicate name stops the application from booting, with an error that names the problem.

## Configuration

Each bot reads its settings from variables built from its name:

| Bot | Token | Webhook secret | Username (optional) |
| --- | --- | --- | --- |
| `default` | `TELEGRAM_TOKEN` | `TELEGRAM_WEBHOOK_SECRET` | `TELEGRAM_USERNAME` |
| any other, such as `admin` | `TELEGRAM_ADMIN_TOKEN` | `TELEGRAM_ADMIN_WEBHOOK_SECRET` | `TELEGRAM_ADMIN_USERNAME` |

Empty values count as missing. Tokens never appear in `Debug` output or logs.

To set a bot's settings in code instead, change the `TelegramConfig` section in `with_config`, which runs after the provider has read the environment, the same way `src/config/database.rs` adjusts database connections:

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use telegram_laravel::{TelegramConfig, TelegramServiceProvider};

use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(TelegramServiceProvider::new().bot("admin", routes::admin_bot::routes));
        })
        .with_config(|config, _env| {
            let telegram = config.section_mut::<TelegramConfig>();

            if let Some(admin) = telegram.bots.iter_mut().find(|bot| bot.name == "admin") {
                admin.username = Some("acme_admin_bot".to_owned());
            }
        })
}
```

Each `BotConfig` has public `name`, `token`, `webhook_secret` and `username` fields. Write the username without the leading `@`: only the environment variable has it removed for you. Don't rename a bot: its routes and webhook URL stay under the name it was registered with.

## The `default` bot

Everything that implicitly means "the default bot" refers to the bot named `default`, including the unprefixed `TELEGRAM_*` variables. A `default` bot is not required, and a single registered bot is never silently treated as the default. If you only register `admin`, the unprefixed variables are ignored.

## Testing

Send a simulated update to a bot with `app.telegram().bot("admin")`, and assert per bot with `telegram.bot("admin")`. See [testing](testing.md).
