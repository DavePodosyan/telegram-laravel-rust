# telegram-laravel

Telegram bots for [Laravel Rust](https://crates.io/crates/laravel-rust), built on the [frankenstein](https://crates.io/crates/frankenstein) Bot API client. You declare routes and handlers, the crate adds the webhook and long polling, middleware, typed buttons, reply keyboards, inline menus, conversations, sending files, inline mode, membership updates, a `Telegram` service, pacing to Telegram's flood limits, console commands for the webhook and the command menu, and a test fake. Every Bot API method is available through frankenstein, which is re-exported as `telegram_laravel::api`.

This crate is a bot framework: routes, handlers, conversations and menus for bots people talk to. It also sends Laravel notifications over Telegram (see [notifications](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/notifications.md)).

## Quick start

```shell
cargo add telegram-laravel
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

```rust
// src/routes/mod.rs
pub mod telegram;
```

```rust
// src/app.rs
use telegram_laravel::TelegramServiceProvider;

// inside Application::configure().with_providers(|providers| { ... })
providers.add(TelegramServiceProvider::routes(routes::telegram::routes));
```

With the provider registered, `laravel telegram:install` gives your coding agent a skill for this package in `.agents/skills/telegram-laravel/`.

```shell
laravel telegram:install
```

```ini
# .env
TELEGRAM_TOKEN=<token from @BotFather>
TELEGRAM_WEBHOOK_SECRET=<a long random string>
# Optional: the bot's username, which saves a getMe call for /start@your_bot commands.
TELEGRAM_USERNAME=<your_bot>
```

Run the bot without a public address by polling for its updates:

```shell
laravel telegram:run
```

Or set the webhook. Telegram then posts updates to `/api/telegram/{bot}/webhook` under your public https `APP_URL`, where `{bot}` is the name the bot was registered under: `default` for the bot registered with `routes(..)` or as `bot("default", ..)`.

```shell
laravel telegram:webhook:set
```

Polling suits a bot on one server, in production too. The webhook suits a bot that runs on several servers. See [running a bot](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/running.md).

The [`demo/`](https://github.com/DavePodosyan/telegram-laravel-rust/tree/main/demo) application in the repository is a small working bot. To run it, set `TELEGRAM_TOKEN` in `demo/.env`, then start the app and its queue worker in one terminal and poll in another:

```shell
cd demo
laravel migrate
laravel dev            # the server and the queue worker
```

```shell
cd demo
laravel telegram:run   # in a second terminal
```

Its `/burst` command sends 40 messages from a queued job chain, so it only works while the worker that `laravel dev` starts is running. `/buy` sends a 1 Star invoice, `/refund` refunds the last payment, `/paysupport` answers Telegram's payment-support requirement, and sending a photo or document makes the bot download it and report its size. To use the webhook instead of polling, set `APP_URL` to a public https address that reaches the app, such as a tunnel, and run `laravel telegram:webhook:set`.

## Documentation

- [Installation](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/installation.md): setup, environment variables and the webhook
- [Routing](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/routing.md): commands, messages, callbacks and fallbacks
- [Handlers](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/handlers.md): the `Context`, replying and keyboards
- [Middleware](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/middleware.md): running code around handlers and sharing values
- [Buttons](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/buttons.md): typed button data, keyboards, editing the tapped message and the loading spinner
- [Menus](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/menus.md): messages whose text and buttons change in place as the person taps
- [Conversations](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/conversations.md): multi-step exchanges that wait for the person's answers
- [Payments](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/payments.md): Telegram Stars invoices, checking before the charge, delivering and refunds
- [Files](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/files.md): finding and downloading what people send
- [Inline mode](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/inline-mode.md): answering `@yourbot query` and hearing about the chosen result
- [Sending messages](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/sending.md): the `Telegram` service outside handlers, errors and pacing
- [Notifications](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/notifications.md): Laravel notifications over Telegram, receiving, queueing and testing
- [Running a bot](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/running.md): polling, the webhook and command menu commands, and flood limits
- [Multiple bots](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/multiple-bots.md)
- [Testing](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/docs/testing.md): simulated updates and assertions

## Tested with

| telegram-laravel | laravel-rust | frankenstein |
| --- | --- | --- |
| 0.5.x | 0.4.x | 0.54 (Bot API 10.5) |
| 0.4.x | 0.3.x | 0.54 (Bot API 10.5) |
| 0.3.x | 0.3.x | 0.54 (Bot API 10.5) |
| 0.2.x | 0.2.x | 0.54 (Bot API 10.5) |
| 0.1.x | 0.2.x | 0.54 (Bot API 10.5) |

## Versioning

laravel-rust is in beta. A new laravel-rust minor release or a breaking frankenstein release means a new minor release of this crate. Each release requires one laravel-rust minor series, such as 0.4, and accepts every patch in it. A weekly [compatibility workflow](https://github.com/DavePodosyan/telegram-laravel-rust/actions/workflows/compat.yml) tests against the latest dependencies.

## License

MIT. See [LICENSE](https://github.com/DavePodosyan/telegram-laravel-rust/blob/main/LICENSE).
