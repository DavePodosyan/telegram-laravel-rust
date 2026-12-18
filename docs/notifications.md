# Notifications

`TelegramChannel` is a Laravel notification channel that sends a `TelegramMessage` to a chat. It sends through the bots you registered with `TelegramServiceProvider`, so it needs no extra setup or environment variables, and its messages are paced to Telegram's flood limits like any other call.

## Writing a notification

A notification method marked `#[via(TelegramChannel)]` returns the message:

```rust
use laravel::notification;
use telegram_laravel::{TelegramChannel, TelegramMessage};

pub struct InvoicePaid {
    pub number: u32,
}

#[notification]
impl InvoicePaid {
    #[via(TelegramChannel)]
    fn telegram(&self, _user: &User) -> TelegramMessage {
        TelegramMessage::text(format!("Invoice <b>#{}</b> is paid.", self.number)).html()
    }
}
```

`TelegramMessage::text` sends text. A file constructor sends a file, and `caption` adds its text:

```rust
TelegramMessage::document("https://example.com/invoice.pdf").caption("Invoice #7")
```

The constructors are `text`, `photo`, `document`, `video`, `audio`, `voice` and `animation`. The options:

| Option | Effect |
| --- | --- |
| `html()` | The text or caption is HTML. |
| `markdown()` | The text or caption is MarkdownV2. |
| `keyboard(keyboard)` | Adds buttons, see [buttons](#buttons). |
| `silent()` | Sends without a notification sound. |
| `no_preview()` | Turns off the link preview of a text message. |
| `bot("admin")` | Sends with this bot, see [choosing a bot](#choosing-a-bot). |

Building a message never fails. A problem, such as a button that doesn't fit, shows up when the notification is sent or queued.

## Receiving

A notifiable receives Telegram notifications by implementing `Receives<TelegramChannel>`. The route is the chat to send to, or `None` to skip the notifiable:

```rust
use laravel::notification::Receives;
use telegram_laravel::TelegramChannel;
use telegram_laravel::api::types::ChatId;

impl Receives<TelegramChannel> for User {
    fn route(&self) -> Option<ChatId> {
        self.telegram_chat_id.map(ChatId::from)
    }
}
```

A user's chat is their `i64` ID, which Telegram gives you in any update they send the bot. A channel is its `@username`, as `ChatId::from("@news".to_owned())`.

Then send it like any notification:

```rust
notification::to(&user).send(InvoicePaid { number: 7 }).await?;
notification::to(&user).queue(InvoicePaid { number: 7 }).await?;
```

## Choosing a bot

Without `bot`, a message goes out through the `default` bot. Name another one with `bot`:

```rust
TelegramMessage::text("Disk is almost full").bot("admin")
```

A name that was not registered fails when the notification is sent. See [multiple bots](multiple-bots.md).

## Buttons

`keyboard` takes the same keyboards as a reply. A `Button::data` carries a [typed value](buttons.md), and the tap reaches the route the bot registered with `bot.callback_data`:

```rust
use telegram_laravel::{Button, Keyboard};

TelegramMessage::text("Invoice #7 is paid.")
    .keyboard(Keyboard::new().row([Button::data("Show", ShowInvoice { id: 7 })]))
```

An invalid button, such as data longer than Telegram allows, fails when the notification is sent or queued, so a bad one never reaches the queue.

## Files

A file is a URL or a Telegram file ID. A `&str` or `String` is always read as one of those, never as a path; a `PathBuf` or `&Path` is a path. A path fails when the notification is sent or queued, because the queue worker that sends it may be on another machine and may not have the file. To send a local file, upload it once, keep the file ID Telegram returns and use that.

## Queueing

A queued notification waits for Telegram's flood limits like any other send, up to the bot's `max_wait`. When pacing still refuses, `send` fails with laravel's `TooManyAttempts` error. A queued delivery then goes back on the queue without using up a try. A direct send fails with that error instead.

Telegram's own 429 and every other failure use the queue's 3 tries, 10 seconds and then 60 seconds apart. See [flood limits](running.md) for pacing.

## Errors

A failed send returns the same error as the other helpers, so the [`TelegramError` checks](sending.md#errors) work on it. When a user blocks the bot, the send fails with `is_blocked()`. Queued, it is retried twice before it fails for good.

To stop messaging a user who blocked the bot, clear the stored chat ID when you hear about it. [`bot.membership`](routing.md#the-bots-membership) runs a handler when the bot is blocked:

```rust
async fn changed(ctx: Context, change: Membership) -> laravel::Result<()> {
    if let Membership::Blocked = change {
        users::forget_chat(ctx.chat_id()?).await?;
    }

    Ok(())
}
```

Or clear it where you send, when the failure says the chat is gone:

```rust
use laravel::notification;
use telegram_laravel::TelegramError;

if let Err(error) = notification::to(&user).send(InvoicePaid { number: 7 }).await {
    if error.is_blocked() {
        user.forget_chat().await?;
    } else {
        return Err(error);
    }
}
```

## Testing

`notification::fake()` records notifications without sending them. Read the message the channel would send with `message::<TelegramChannel>()`:

```rust
use laravel::notification;
use telegram_laravel::TelegramChannel;

#[laravel::test]
async fn invoice_is_announced(app: Application) {
    let notifications = notification::fake();
    let user = User::with_chat(42);

    notification::to(&user).send(InvoicePaid { number: 7 }).await.unwrap();

    notifications.assert_sent_to_where::<InvoicePaid>(&user, |sent| {
        sent.message::<TelegramChannel>()
            .is_some_and(|message| message.body() == Some("Invoice <b>#7</b> is paid."))
    });
}
```

`body()` is the text, `method()` the Bot API method, `file()` the file, `bot_name()` the chosen bot, `keyboard_markup()` the keyboard and `is_silent()` the option.

To check the request itself, fake Telegram instead and assert on the call:

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn invoice_reaches_telegram(app: Application) {
    let telegram = app.swap(Telegram::fake());

    notification::to(&User::with_chat(42)).send(InvoicePaid { number: 7 }).await.unwrap();

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == 42 && p["parse_mode"] == "HTML");
}
```

See [testing](testing.md).
