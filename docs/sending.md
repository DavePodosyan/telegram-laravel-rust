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

`Telegram` dereferences to the `default` bot's client. Every Bot API method comes from frankenstein's `AsyncTelegramApi` trait, so import the trait to call them. Params and types live under `telegram_laravel::api`, which re-exports frankenstein. To message a user from a Laravel notification, see [notifications](notifications.md).

## Other bots

Pick a bot by name with `bot`:

```rust
telegram.bot("admin").send_message(&params).await?;
```

`bot` never fails. A name that was not registered, or a bot without a token, fails when you use the client.

## Errors

When a call fails, `TelegramError` (in the prelude) tells you what Telegram meant, so you can decide what to do about the chat. The checks work on frankenstein's `Error` from a direct call, on the `laravel::Error` from `ctx.reply(..)`, `ctx.answer_callback()`, `ctx.edit(..)` or `telegram.username()`, and on either after `?`:

| Check | True for |
| --- | --- |
| `is_blocked()` | 403: the user blocked the bot |
| `is_deactivated()` | 403: the user deleted their account |
| `is_kicked()` | 403: the bot was removed from the group or channel |
| `is_chat_not_found()` | 400: the chat doesn't exist, or the bot never talked to it |
| `is_unreachable()` | any 403, or chat not found: stop messaging this chat |
| `is_not_modified()` | 400: an edit that changes nothing |
| `is_message_gone()` | 400: the message to edit or delete is gone, or can't be edited or deleted any more |
| `is_rate_limited()` | 429: Telegram's flood limit |

`telegram_code()` and `telegram_description()` return Telegram's `error_code` and `description`, and `retry_after()` the wait Telegram asked for. For any error that isn't Telegram refusing a call, such as a network failure or a handler's own error, every check is `false` and every value `None`.

```rust
use telegram_laravel::prelude::*;

match ctx.reply("Your order shipped").await {
    Ok(_) => {}
    Err(error) if error.is_blocked() => tracing::info!("the user blocked the bot"),
    Err(error) => return Err(error),
}
```

The package's helpers fail with an `ApiError`, whose message is Telegram's description alone, such as `Bad Request: chat not found`, and whose `source()` is frankenstein's error. A direct call such as `telegram.send_message(&params).await?` returns frankenstein's error unchanged, and its text is frankenstein's `Display`, which wraps the description:

```text
Api Error ErrorResponse { ok: false, description: "Bad Request: chat not found", error_code: 400, parameters: None }
```

For the clean message, wrap it in `ApiError`; the checks still work:

```rust
use telegram_laravel::ApiError;

telegram.send_message(&params).await.map_err(ApiError::from)?;
```

The package adds its own errors, with these descriptions:

```text
Set TELEGRAM_TOKEN to use the `default` Telegram bot.
No Telegram bot named `x` is registered. Registered bots: default, admin.
No Telegram bot named `default` is registered. Registered bots: admin. Register a `default` bot, or reach another with telegram.bot(name).
```

In order: the bot is registered but has no token (named bots read `TELEGRAM_<NAME>_TOKEN`); the name passed to `bot` is not registered; only named bots are registered, so use `bot`. They aren't Telegram refusals, so `telegram_code()` is `None` for them; their `error_code` is `0`:

```text
Api Error ErrorResponse { ok: false, description: "Set TELEGRAM_TOKEN to use the `default` Telegram bot.", error_code: 0, parameters: None }
```

The flood-limit error [pacing](#pacing) returns when the wait doesn't fit the budget is a `429`, so `is_rate_limited()` is true and `retry_after()` says how long to wait.

Tokens never appear in errors, logs or `Debug` output.

### Broadcasting to subscribers

A job that sends to one subscriber marks them inactive once Telegram says the chat can't be reached, and goes back on the queue when the flood limit refuses it:

```rust
use std::time::Duration;

use laravel::model::update;
use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};
use telegram_laravel::ApiError;
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendMessageParams;
use telegram_laravel::prelude::*;

use crate::models::Subscriber;

#[derive(Queueable)]
pub struct SendAnnouncement {
    pub subscriber: Subscriber,
    pub text: String,
}

#[job(retry_for = 1.hours(), max_errors = 3)]
impl SendAnnouncement {
    async fn handle(self, attempt: &Attempt, telegram: Inject<Telegram>) -> laravel::Result<()> {
        let mut subscriber = self.subscriber;
        let params = SendMessageParams::builder()
            .chat_id(subscriber.chat_id)
            .text(self.text)
            .build();

        match telegram.send_message(&params).await {
            Ok(_) => {}
            Err(error) if error.is_unreachable() => {
                update!(subscriber { active: false }).await?;
            }
            Err(error) if error.is_rate_limited() => {
                attempt.release(error.retry_after().unwrap_or(Duration::from_secs(5)));
            }
            Err(error) => return Err(ApiError::from(error).into()),
        }

        Ok(())
    }
}
```

See [running a bot](running.md#broadcasting-from-a-job) for checking the limit with `pace` before sending.

## Sending files

In a handler, `ctx.reply_photo`, `reply_document`, `reply_video`, `reply_audio`, `reply_voice` and `reply_animation` send a file to the update's chat, in its forum topic if it has one. Outside handlers, the same sends are `photo`, `document`, `video`, `audio`, `voice` and `animation` on a client, which also take the chat:

```rust
use std::path::Path;
use telegram_laravel::prelude::*;

async fn report(ctx: Context) -> laravel::Result<()> {
    ctx.reply_document(Path::new("storage/report.pdf"))
        .caption("<b>Monthly report</b>")
        .html()
        .await?;

    Ok(())
}

async fn announce(telegram: Inject<Telegram>) -> laravel::Result<()> {
    telegram.photo(42, "https://example.com/cat.jpg").silent().await?;

    Ok(())
}
```

The `file` is one of:

- a `&str` or `String`: a file ID or a URL, which Telegram fetches itself;
- a `&Path` or `PathBuf`: a file on disk, uploaded with the call;
- a [`FileRef`](files.md), such as `ctx.file().unwrap()`, to send back what someone sent you;
- frankenstein's `FileUpload`.

A string is never read as a path, so wrap a path in `Path::new`. When the file can't be read, the call fails with an error that names the path.

The builder takes `.caption(text)`, `.html()` or `.markdown()` for the caption's format, `.keyboard(..)` like `ctx.reply`, and `.silent()`. Telegram's other options are available through frankenstein's `send_photo` and the like.

In tests, a path shows up in the params as `{"path": ..}` and the file isn't opened. See [testing](testing.md).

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
