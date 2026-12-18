# Installation

| telegram-laravel | laravel-rust | frankenstein |
| --- | --- | --- |
| 0.5.x | 0.4.x | 0.54 (Bot API 10.5) |
| 0.4.x | 0.3.x | 0.54 (Bot API 10.5) |
| 0.3.x | 0.3.x | 0.54 (Bot API 10.5) |
| 0.2.x | 0.2.x | 0.54 (Bot API 10.5) |
| 0.1.x | 0.2.x | 0.54 (Bot API 10.5) |

Add the crate to your application:

```shell
cargo add telegram-laravel
```

Declare the bot's handlers in `src/routes/telegram.rs`, starting with `/start`:

```rust
use telegram_laravel::prelude::*;

pub fn routes(bot: &mut Bot) {
    bot.command("start", start);
}

async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply("Welcome!").await?;

    Ok(())
}
```

Add the module to `src/routes/mod.rs`:

```rust
pub mod telegram;
```

Register the service provider in `src/app.rs`, passing the function that declares your bot's handlers:

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use telegram_laravel::TelegramServiceProvider;

use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure().with_providers(|providers| {
        providers.add(TelegramServiceProvider::routes(routes::telegram::routes));
    })
}
```

Install the agent skill, so coding agents such as Claude Code or Codex build the bot from this version's docs instead of guessing:

```shell
laravel telegram:install
```

It writes `SKILL.md` and `scripts/docs-path.sh` to `.agents/skills/telegram-laravel/`, next to the framework's skills, and lists the setup the bot still needs. The command exists only once the application uses the crate, so add the routes and register the provider first. The skill points at the crate's docs through `cargo metadata` and copies none of them. After upgrading the crate, run `laravel telegram:install --force` to replace the skill with the new version's; without `--force`, a file that differs from this version's skill, because you edited it or it's from an older version, stops the command before it writes anything.

Create a bot with [@BotFather](https://t.me/BotFather) and add its settings to `.env`:

```ini
TELEGRAM_TOKEN=123456:ABC-DEF
TELEGRAM_WEBHOOK_SECRET=a-long-random-string
TELEGRAM_USERNAME=my_bot
```

`TELEGRAM_USERNAME` is optional, and may be written with or without a leading `@`. A missing token does not stop the application from booting, so tests and local tooling run without one. `TELEGRAM_MAX_WAIT` and `TELEGRAM_PACING` tune how calls are [paced](running.md#pacing) to Telegram's flood limits, and `TELEGRAM_DEDUPE=false` turns off [duplicate-update protection](running.md#duplicate-updates).

To run more than one bot, see [multiple bots](multiple-bots.md).

To try the bot without a public address, poll for its updates instead of setting a webhook:

```shell
laravel telegram:run
```

See [running a bot](running.md) for polling in production and for choosing between the two.

## Webhook

Telegram posts updates to `POST /api/telegram/{bot}/webhook`, where `{bot}` is the name the bot was registered under (`default` for the bot registered with `TelegramServiceProvider::routes(..)` or as `bot("default", ..)`). Set `APP_URL` to the application's public https address, then register the webhook:

```shell
laravel telegram:webhook:set
```

The command points Telegram at the route under `APP_URL`, such as `https://example.com/api/telegram/default/webhook`, and passes the bot's webhook secret. Pass `--url` to use another address. `telegram:webhook:info` shows what Telegram has. See [running a bot](running.md#setting-the-webhook).

The route lives in the `api` group, so it has no session or CSRF check. Telegram sends the secret in the `X-Telegram-Bot-Api-Secret-Token` header, and the webhook compares it with `TELEGRAM_WEBHOOK_SECRET` (`TELEGRAM_ADMIN_WEBHOOK_SECRET` for `admin`). A bot without a secret rejects every request, so set one before going live.

| Status | When |
| --- | --- |
| `404` | No bot has that name. |
| `403` | The secret header is missing or wrong, or the bot has no secret. |
| `400` | The body isn't a JSON object with an integer `update_id`. |
| `503` | An update waited more than 25 seconds for the lock of the person's [conversation](conversations.md#one-update-at-a-time) or of the tapped [menu](menus.md#one-tap-at-a-time), or the cache store failed while taking that lock or loading the conversation or menu (logged at error level). A callback query answered `503` isn't answered, so its spinner keeps going until Telegram sends it again. |
| `200` | Everything else: handled, unmatched, an update frankenstein can't read (such as a kind this version doesn't know, logged at debug level with the reason), and handler errors, including panics. |

The checks run in that order, and the `503` comes last, when the update is handled. Telegram re-sends an update until it gets a `2xx`, so a failing or panicking handler still answers `200`. The error is logged at error level with the bot name and `update_id`, and passed to `laravel::report`, so nothing is dropped silently.

In tests, with `Telegram::fake()`, a failing handler answers `500` with the error text as the body, so the test fails with the reason. Send the header `X-Telegram-Laravel-Allow-Errors: 1` to get the production `200` instead, or call `allow_errors()` on a simulated update. See [testing](testing.md).

## Slow handlers

Laravel Rust gives each request 30 seconds by default and answers `503 Service Unavailable` after that. Telegram treats a `503` like any other failure and sends the update again, so a slow handler can run twice. Keep handlers short: reply quickly and hand slow work to a queued job, as `docs/queues.md` in the `laravel-rust` crate describes. Waiting for Telegram's flood limits counts too, up to the bot's [wait budget](running.md#the-wait-budget).

## Several servers

[Conversations](conversations.md), [menus](menus.md), [pacing](running.md#pacing) counts and [duplicate-update](running.md#duplicate-updates) claims are kept in the app's cache, so an app that runs on more than one server needs a cache store they share, such as `CACHE_STORE=database` or `redis`. With the in-memory store, each server has its own conversations and menus, and a duplicate update arriving at another server is handled again.
