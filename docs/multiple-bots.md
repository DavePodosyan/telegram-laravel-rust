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

## The `default` bot

Everything that implicitly means "the default bot" refers to the bot named `default`, including the unprefixed `TELEGRAM_*` variables. A `default` bot is not required, and a single registered bot is never silently treated as the default. If you only register `admin`, the unprefixed variables are ignored.

## Testing

Send a simulated update to a bot with `app.telegram().bot("admin")`, and assert per bot with `telegram.bot("admin")`. See [testing](testing.md).
