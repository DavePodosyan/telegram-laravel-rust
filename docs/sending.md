# Sending messages

Handlers answer through their own context, but any other code, such as a job or a console command, sends through the `Telegram` service. Ask for it like any container service:

```rust
use laravel::prelude::*;
use telegram_laravel::Telegram;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;

pub async fn notify(telegram: Inject<Telegram>) -> laravel::Result<()> {
    let params = SendMessageParams::builder().chat_id(42).text("Deployed").build();
    telegram.send_message(&params).await?;

    Ok(())
}
```

`Telegram` dereferences to the `default` bot's client. Every Bot API method comes from frankenstein's `AsyncTelegramApi` trait, so import the trait to call them. Params and types live under `telegram_laravel::api`, which re-exports frankenstein.

## Other bots

Pick a bot by name with `bot`:

```rust
telegram.bot("admin").send_message(&params).await?;
```

`bot` never fails. A name that was not registered, or a bot without a token, fails when you use the client.

## Errors

Requests return frankenstein's `Error`. The package adds these messages:

```text
Set TELEGRAM_TOKEN to use the `default` Telegram bot.
No Telegram bot named `x` is registered. Registered bots: default, admin.
No Telegram bot named `default` is registered. Register one, or name the bot: telegram.bot("admin").
```

In order: the bot is registered but has no token (named bots read `TELEGRAM_<NAME>_TOKEN`); the name passed to `bot` is not registered; only named bots are registered, so call `bot` (the hint names the first registered bot).

Tokens never appear in errors, logs or `Debug` output.

## The bot's username

`telegram.username().await?` returns the `TELEGRAM_USERNAME` value, or else asks Telegram once with `getMe` and remembers the answer.

## Testing

Swap in the fake after creating the application, then send as usual:

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn announces_deploys(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("getChatMemberCount", json!(3));

    // ...run the code under test...

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == 42);
}
```

The fake records every request, answers `true` for methods that return a boolean, and returns a message with the next `message_id` for the send and edit methods. For any other method, call `respond` with the `result` you want first; otherwise the request fails and the error says so. `respond`, `sent` and the assertions panic when called on a `Telegram` that is not the fake. See [testing](testing.md) for the assertions and for simulating incoming updates.
