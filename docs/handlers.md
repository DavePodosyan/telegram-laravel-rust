# Handlers

A handler is an `async fn` that answers an update. It takes the update's `Context` first, then any services it needs as `Inject<T>`, and returns `laravel::Result<()>`:

```rust
use laravel::prelude::*;
use telegram_laravel::Context;

use crate::services::Cards;

pub async fn start(ctx: Context, cards: Inject<Cards>) -> laravel::Result<()> {
    let user = ctx.from()?;
    let count = cards.count_for(user.id).await?;

    ctx.reply(format!("Hi {}, you have {count} cards.", user.first_name)).await?;

    Ok(())
}
```

Handlers are registered in your route file, as [routing](routing.md) describes.

## Arguments and return types

- The first argument is always `Context`.
- Up to 8 `Inject<T>` arguments follow. Each is resolved from the container with `laravel::resolve::<T>()` when the handler runs, so register the service with `with_services` or `#[singleton]`, as `docs/container.md` in the `laravel-rust` crate describes. A service that isn't registered fails the update with an error naming its type.
- The handler returns `laravel::Result<()>`, so `?` works on queries, HTTP calls and the Bot API, or `()` when nothing can fail.

A route for typed button data or a payment payload takes the decoded value as its second argument, so the shape is `Context`, then the value, then up to 8 `Inject<T>` services. [Buttons](buttons.md) covers `callback_data` and [payments](payments.md) covers `pre_checkout`, `paid` and `refunded`. A plain handler passed to one of those routes doesn't compile.

A handler with any other shape doesn't compile, and the error says what a handler may take:

```text
error[E0277]: `fn(String, Inject<Cards>) -> impl Future<Output = ()> {start}` isn't a Telegram handler
    = note: a handler takes `Context` first, then up to 8 `Inject<T>` services, and returns `laravel::Result<()>` or `()`; read config with `laravel::config().section::<T>()`
```

## Configuration

Handlers can't take `Section<T>` arguments yet. Read a configuration section with `laravel::config()` instead:

```rust
use telegram_laravel::Context;

use crate::config::CardsConfig;

pub async fn limit(ctx: Context) -> laravel::Result<()> {
    let config = laravel::config();
    let cards = config.section::<CardsConfig>();

    ctx.reply(format!("You may keep {} cards.", cards.limit)).await?;

    Ok(())
}
```

## Context

`Context` is the handler's view of the current update. It's cheap to clone.

| Method | Returns |
| --- | --- |
| `ctx.update()` | `&api::updates::Update`, the full update |
| `ctx.message()` | `Option<&Message>`, for a new message |
| `ctx.text()` | `Option<&str>`, the text, or else the caption, of a new message (`Update.message`). It is `None` for edited messages, channel posts and other updates |
| `ctx.command_args()` | `Option<&str>`, the text after the command (`/start abc` gives `abc`) |
| `ctx.callback_data()` | `Option<&str>`, the data after the matched prefix |
| `ctx.data::<T>()` | `laravel::Result<T>`, the tapped button's [typed data](buttons.md) |
| `ctx.from()` | `laravel::Result<&User>`, the user behind the update (see below) |
| `ctx.chat_id()` | `laravel::Result<i64>`, the chat the update happened in (see below) |
| `ctx.bot_name()` | `&str`, the bot that received the update, such as `"default"` |
| `ctx.reply(text)` | a reply builder (below) |
| `ctx.reply_photo(file)` | a builder that sends a file to the update's chat. `reply_document`, `reply_video`, `reply_audio`, `reply_voice` and `reply_animation` do the same. See [sending](sending.md). |
| `ctx.inline_query()` | `Option<&str>`, the text of an inline query. See [inline mode](inline-mode.md). |
| `ctx.inline_offset()` | `Option<&str>`, the offset Telegram sends when a person scrolls to the end of the results |
| `ctx.chosen_inline_result()` | `Option<&ChosenInlineResult>`, the result a person picked |
| `ctx.answer_inline(results)` | a builder for `answerInlineQuery` |
| `ctx.answer_callback()` | a builder for `answerCallbackQuery`, for the current callback query |
| `ctx.edit(text)` | a builder that edits the message whose button was tapped. See [buttons](buttons.md#editing-the-tapped-message). |
| `ctx.open(menu)` | sends a [menu](menus.md) and saves its state |
| `ctx.api()` | this bot's full Bot API client |
| `ctx.set(value)` | stores a typed value for later middleware and the handler |
| `ctx.get::<T>()` | `laravel::Result<T>`, a value stored with `set` |

`from` returns the sender of every message kind (new, edited, channel and business messages), and the user of a callback query, inline query, chosen inline result, widget query, shipping query, pre-checkout query, paid media purchase, chat member change (`my_chat_member`, `chat_member`), join request, business connection, managed bot or subscription update. For a poll answer or message reaction it is the user when there is one: anonymous votes and reactions come from a chat instead.

`chat_id` returns the chat of every message kind, of a callback query's message, and of widget queries, chat member changes, join requests, message reactions and reaction counts, chat boosts and removed boosts, deleted business messages and stopped message generation.

Both fail for other updates, such as an inline query's chat or a channel post's sender, and the error names the update's kind. `get` fails when no middleware set a value of that type, and the error names the type. See [middleware](middleware.md) for `set` and `get`.

## Replying

`ctx.reply(text)` returns a builder that sends a message to the update's chat when awaited, and returns the sent `Message`. When the update's message, or the message of a pressed button, is in a forum topic, the reply goes to the same topic. The builder does nothing until it is awaited, and the compiler warns when it isn't:

```rust
ctx.reply("Saved!").await?;
ctx.reply("<b>Card added</b>").html().keyboard(markup).silent().await?;
```

| Builder method | Effect |
| --- | --- |
| `.html()` | parses the text as HTML |
| `.markdown()` | parses the text as MarkdownV2 |
| `.keyboard(markup)` | attaches a keyboard |
| `.silent()` | sends without a notification sound |
| `.no_preview()` | disables the link preview |

`.keyboard(...)` takes a [`Keyboard`](buttons.md#keyboards), the short way to build inline buttons, a `ReplyKeyboard` (see [buttons](buttons.md)), or an `InlineKeyboardMarkup`, `ReplyKeyboardMarkup`, `ReplyKeyboardRemove`, `ForceReply` or `ReplyMarkup` directly, without wrapping, through the `IntoReplyMarkup` trait:

```rust
use telegram_laravel::api::types::{InlineKeyboardButton, InlineKeyboardMarkup};

let markup = InlineKeyboardMarkup::builder()
    .inline_keyboard(vec![vec![
        InlineKeyboardButton::builder().text("Show").callback_data("cards:5").build(),
    ]])
    .build();

ctx.reply("Your card").keyboard(markup).await?;
```

`ctx.answer_callback()` answers the current callback query, which stops the button's loading spinner:

```rust
ctx.answer_callback().text("Deleted").alert().await?;
```

`.text(...)` shows a notification and `.alert()` shows it as an alert. Calling `answer_callback` for an update that isn't a callback query fails. A callback query nothing answered is answered without text once the update has been handled, so the spinner always stops. See [buttons](buttons.md#stopping-the-spinner).

## Anything else

Every other Bot API method goes through `ctx.api()`, with frankenstein's parameter types under `telegram_laravel::api`:

```rust
use telegram_laravel::api::AsyncTelegramApi;
use telegram_laravel::api::methods::SendPhotoParams;

let params = SendPhotoParams::builder().chat_id(ctx.chat_id()?).photo(url).build();
ctx.api().send_photo(&params).await?;
```

Test handlers by simulating updates against your routes: see [testing](testing.md).
