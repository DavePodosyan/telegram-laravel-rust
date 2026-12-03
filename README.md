# telegram-laravel

Telegram bots for [Laravel Rust](https://crates.io/crates/laravel-rust), built on the [frankenstein](https://crates.io/crates/frankenstein) Bot API client. You declare routes and handlers, the crate adds the webhook, middleware, a `Telegram` service and a test fake. Every Bot API method is available through frankenstein, which is re-exported as `telegram_laravel::api`.

## Quick start

```shell
cargo add telegram-laravel
```

```rust
// src/app.rs
providers.add(TelegramServiceProvider::routes(routes::telegram::routes));
```

```rust
// src/routes/telegram.rs
use telegram_laravel::prelude::*;

pub fn routes(bot: &mut Bot) {
    bot.command("start", start);
}

async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Welcome!").await?;

    Ok(())
}
```

```ini
# .env
TELEGRAM_TOKEN=<token from @BotFather>
TELEGRAM_WEBHOOK_SECRET=<a long random string>
```

Telegram delivers updates to `POST /api/telegram/{bot}/webhook` (`default` is the first bot's name). The `telegram:webhook:set` command and other console commands come in a later milestone, so register the webhook with one request for now:

```shell
curl "https://api.telegram.org/bot<token>/setWebhook" \
  --data-urlencode "url=https://<your-domain>/api/telegram/default/webhook" \
  --data-urlencode "secret_token=<the webhook secret>"
```

The `demo/` application in this repository is a small working bot.

## Documentation

- [Installation](docs/installation.md): setup, environment variables and the webhook
- [Routing](docs/routing.md): commands, messages, callbacks and fallbacks
- [Handlers](docs/handlers.md): the `Context`, replying and keyboards
- [Middleware](docs/middleware.md): running code around handlers and sharing values
- [Sending messages](docs/sending.md): the `Telegram` service outside handlers
- [Multiple bots](docs/multiple-bots.md)
- [Testing](docs/testing.md): simulated updates and assertions

## Tested with

| telegram-laravel | laravel-rust | frankenstein |
| --- | --- | --- |
| 0.1.x | 0.1.5 - 0.1.x | 0.54 (Bot API 10.5) |

## Versioning

laravel-rust is in beta. A new laravel-rust minor release (0.2) or a breaking frankenstein release means a new minor release of this crate. The crate requires laravel-rust `0.1.5` or newer in the 0.1 series, so applications on later 0.1 patches can install it. A weekly [compatibility workflow](.github/workflows/compat.yml) tests against the latest dependencies and against the minimum versions.
