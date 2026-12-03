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

Requests return frankenstein's `Error`. The package adds these descriptions:

```text
Set TELEGRAM_TOKEN to use the `default` Telegram bot.
No Telegram bot named `x` is registered. Registered bots: default, admin.
No Telegram bot named `default` is registered. Registered bots: admin. Register a `default` bot, or reach another with telegram.bot(name).
```

In order: the bot is registered but has no token (named bots read `TELEGRAM_<NAME>_TOKEN`); the name passed to `bot` is not registered; only named bots are registered, so use `bot`.

`ctx.reply(...)`, `ctx.answer_callback()` and `telegram.username()` fail with the description alone, exactly as listed above, and so do Telegram's own refusals, such as `Bad Request: chat not found`.

A direct call such as `telegram.send_message(&params).await?` returns frankenstein's error unchanged, and its text is frankenstein's `Display`, which wraps the description:

```text
Api Error ErrorResponse { ok: false, description: "Set TELEGRAM_TOKEN to use the `default` Telegram bot.", error_code: 500, parameters: None }
```

To get the description itself, match the `Api` variant:

```rust
use telegram_laravel::api::Error;

match telegram.send_message(&params).await {
    Ok(response) => println!("sent message {}", response.result.message_id),
    Err(Error::Api(response)) => tracing::warn!("Telegram refused: {}", response.description),
    Err(error) => return Err(error.into()),
}
```

Tokens never appear in errors, logs or `Debug` output.

## Pacing

Calls wait for Telegram's flood limits before they go out: 30 a second for the bot, 3 messages every 3 seconds to a private chat, and 20 a minute to a group or channel. A call that would wait longer than the bot's budget, 10 seconds unless `TELEGRAM_MAX_WAIT` says otherwise, returns a `429` `Error::Api` instead, with `parameters.retry_after` set to the seconds to wait. Telegram's own `429`s are retried when they fit the budget.

A queued job that would rather go back on the queue than wait checks the limits first:

```rust
telegram.pace(chat_id).await??;
```

`pace` returns `TooManyAttempts` when the chat or the bot is at its limit, and `??` hands it to the queue, which releases the job until the limit allows it. See [running a bot](running.md#pacing) for what counts toward each limit, the budget, and the broadcast-job recipe.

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

The fake records every request, answers `true` for methods that return a boolean, and returns a message for the methods that return one (the send, edit and live location methods, `sendGame` and `setGameScore`). A sent message gets the next `message_id`, and an edited one keeps its own. `copyMessage` gets a new `message_id`, `copyMessages` and `forwardMessages` one per id, and `sendMediaGroup` one message per item. For any other method, call `respond` with the `result` you want first; otherwise the request fails and the error says so. To make a call fail as Telegram would, call `fail(method, code, description)`, such as `telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user")`. `respond`, `fail`, `sent` and the assertions panic when called on a `Telegram` that is not the fake. See [testing](testing.md) for the assertions and for simulating incoming updates.
