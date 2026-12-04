# Buttons

An inline button carries a piece of data. When someone taps it, Telegram sends that data back in a callback query. With typed button data, the data is a Rust value: you put a value on the button, and the route that handles the tap gets it back, parsed. A typo in button data is a compile error, not a button that does nothing.

For a message whose buttons change it in place, such as a settings screen, see [menus](menus.md).

## Typed button data

A button's data is any struct or enum that implements `CallbackData`:

```rust
use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

#[derive(Serialize, Deserialize)]
pub struct Vote {
    pub poll: u32,
    pub choice: Choice,
}

#[derive(Serialize, Deserialize)]
pub enum Choice {
    Yes,
    No,
}

impl CallbackData for Vote {
    const PREFIX: &'static str = "vote";
}
```

Put it on a button with `Button::data`, and route its taps with `bot.callback_data`:

```rust
pub async fn show(ctx: Context) -> laravel::Result<()> {
    let keyboard = Keyboard::new().row([
        Button::data("Yes", Vote { poll: 7, choice: Choice::Yes }),
        Button::data("No", Vote { poll: 7, choice: Choice::No }),
    ]);

    ctx.reply("Do you agree?").keyboard(keyboard).await?;

    Ok(())
}

pub async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
    ctx.answer_callback().text(format!("Thanks for voting on poll {}", vote.poll)).await?;

    Ok(())
}
```

```rust
pub fn routes(bot: &mut Bot) {
    bot.command("poll", polls::show);
    bot.callback_data(polls::vote);
}
```

A `callback_data` handler takes `Context`, then the decoded value, then up to 8 `Inject<T>` services. The value's type picks the route, so a handler that ignores it still names it. For a `Dismiss` button, a unit struct:

```rust
#[derive(Serialize, Deserialize)]
pub struct Dismiss;

impl CallbackData for Dismiss {
    const PREFIX: &'static str = "dismiss";
}
```

Its handler ignores the value but still names it:

```rust
pub async fn dismiss(ctx: Context, _: Dismiss) -> laravel::Result<()> {
    ctx.edit("Dismissed.").await
}
```

A closure has to type the value parameter for the same reason: `bot.callback_data(|ctx: Context, vote: Vote| async move { .. })`.

`ctx.data::<T>()` decodes the tapped button's data anywhere else, such as in middleware. It fails with a hint when the update isn't a button tap with data, or when the data isn't a `T`. Inside a `callback_data` route, `ctx.callback_data()` is the raw text after `PREFIX:`.

`PREFIX` starts every button's data and tells the bot which type a tap belongs to. Keep it short: it counts toward the size limit. It must be non-empty and contain no `:`. Each prefix belongs to one type on a bot: registering two `callback_data` routes, or a route and a [menu](menus.md), with the same prefix panics when the routes are built, with a hint. Raw `callback(..)` prefixes don't count, so an overlapping raw prefix, or a `callback("", h)` catch-all, is fine.

## Routing

`bot.callback_data(h)` matches a callback query whose data is `PREFIX`, or starts with `PREFIX:`, **and** decodes as the `T` that `h` takes. Like `callback` routes, it ends the person's [conversation](conversations.md#interrupting) and runs.

Data with the prefix that doesn't decode, such as an old button from before the type changed, doesn't match. Routing goes on to later routes and the fallback, and a debug log names the type and the decode error. When nothing else takes it, the tap still gets the [automatic answer](#stopping-the-spinner), so its spinner stops.

Typed routes are ordinary routes, tried in registration order. Taps on a [menu](menus.md) are the exception: they're matched before any route.

`bot.callback("prefix", h)` keeps working for raw string data. Use `Button::raw` to build its buttons.

## The format

Button data is short, readable text, so it fits Telegram's limit and reads well in logs. `PREFIX` comes first, then each field after a `:`, in declaration order:

| Value | Data |
| --- | --- |
| `Vote { poll: 7, choice: Choice::Yes }` | `vote:7:Yes` |
| a unit struct, `struct Refresh;` | `refresh` |
| an enum: `SettingsAction::Pick(Lang::En)`, `SettingsAction::Back` | `settings:Pick:En`, `settings:Back` |
| `bool` | `1` or `0` |
| `None` | an empty field: `p:1::3` |
| `Some(String::new())` | `\0`, so it stays distinct from `None` |
| `"a:b"` | `a\:b`. `:` and `\` are escaped with `\`. |

A top-level enum writes the variant name, then the variant's fields. Serde renames are respected, so a variant renamed to `y` is written `y`.

Fields may be integers, floats, `bool`, `char`, strings, enums without data (written as the variant name), and `Option` of those. Nested structs, sequences, maps and enums with data can't be fields: encoding them fails with a hint naming the type and the field.

Telegram allows 64 bytes of callback data. A value that encodes to more fails with a hint giving its size. Shorten the prefix and the values, or store the details and put their id on the button.

`telegram_laravel::callback_data::encode(&value)` and `decode::<T>(data)` turn values into data and back, for unit tests and logs.

### Unsupported serde attributes

Fields are matched by position, not by name, so attributes that change which fields are written, or which names are read, can't be used: `#[serde(alias)]`, `#[serde(skip_serializing)]`, `#[serde(skip_serializing_if)]` and `#[serde(flatten)]`. Every value is decoded again as it's encoded, so these fail with a hint when `encode` runs or the reply or edit carrying the button is sent, in tests too, instead of when someone taps it. Building the button itself still succeeds, as [keyboards](#keyboards) describes. `skip_serializing_if` fails as soon as it skips a field. `#[serde(rename)]`, `#[serde(skip)]` and `#[serde(default)]` work.

## Changing a type

Buttons stay in chats long after you deploy, so a change to a `CallbackData` type meets data written by the old version.

These keep old buttons working:

- Renaming a field, in Rust or with `#[serde(rename)]`. Field names are never written.
- Renaming the Rust type. Only `PREFIX` is written.
- Adding a field at the end with `#[serde(default)]`. Old data decodes with the default.
- Adding an `Option` field at the end of a struct, or of an enum variant with named fields. Old data decodes with `None`, even without `#[serde(default)]`.

These break old buttons:

- Changing `PREFIX`.
- Renaming an enum variant, in Rust or with `#[serde(rename)]`.
- Removing or reordering fields. Reordered fields of the same type are the worst case: they decode into each other without an error.
- Adding a field anywhere but the end, or at the end without a default.
- Changing a field's type, unless the old text still parses as the new type, as `u8` to `u32` does.

An old button that no longer decodes falls through to later routes, then gets the automatic answer. On a menu it [expires the menu](menus.md#expired-menus).

## Keyboards

`Keyboard` builds inline buttons row by row:

```rust
let keyboard = Keyboard::new()
    .row([
        Button::data("Yes", Vote { poll: 7, choice: Choice::Yes }),
        Button::data("No", Vote { poll: 7, choice: Choice::No }),
    ])
    .row([Button::url("Read more", "https://example.com")]);

ctx.reply("Do you agree?").keyboard(keyboard).await?;
```

| Button | Tapping it |
| --- | --- |
| `Button::data(text, value)` | sends `value` back, for a `callback_data` route |
| `Button::url(text, url)` | opens the link |
| `Button::raw(text, "cards:5")` | sends the string as is, for a `callback("cards:", ..)` route |

Building a button never fails. When a value can't be encoded, because a field type isn't supported or it's over 64 bytes, awaiting the reply or edit that carries it fails with the reason before anything is sent. `.keyboard(..)` also still takes frankenstein's `InlineKeyboardMarkup` and the other markups, as [handlers](handlers.md#replying) describes.

## Reply keyboards

`ReplyKeyboard` replaces the person's own keyboard. Pressing one of its buttons sends the button's label as an ordinary message, which a `bot.text(..)` route handles:

```rust
use telegram_laravel::prelude::*;

async fn menu(ctx: Context) -> laravel::Result<()> {
    ctx.reply("What next?")
        .keyboard(
            ReplyKeyboard::new()
                .row(["⚙️ Settings", "❓ Help"])
                .row([KeyButton::contact("Share my number")])
                .resize()
                .placeholder("Pick one"),
        )
        .await?;

    Ok(())
}

fn routes(bot: &mut Bot) {
    bot.command("menu", menu);
    bot.text("⚙️ Settings", settings::show);
    bot.text("❓ Help", help::show);
}
```

A string in `.row(..)` is a text button. `KeyButton::contact(text)` and `KeyButton::location(text)` ask the person to share their phone number or location. The shared contact or location arrives as a message without text, for a `bot.message(..)` route.

| Option | Effect |
| --- | --- |
| `.resize()` | fits the keyboard to its buttons |
| `.one_time()` | hides the keyboard after one press |
| `.persistent()` | keeps the keyboard shown when the person closes it |
| `.placeholder(text)` | the hint in the input field |
| `.selective()` | shows it only to the people the message mentions or replies to |

Take the keyboard away with `ctx.reply("Done").keyboard(ReplyKeyboard::remove())`.

A `text` route matches a message whose text, trimmed, is exactly the registered text, case-sensitive. Like a command, it ends the person's [conversation](conversations.md#interrupting). `bot.message(..)` catch-alls skip text that a `text` route claims, wherever they're registered. See [routing](routing.md#matching-rules).

## Editing the tapped message

`ctx.edit(text)` changes the message whose button was tapped:

```rust
pub async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
    ctx.edit(format!("You voted on poll {}. Thanks!", vote.poll))
        .keyboard(Keyboard::new())
        .await?;

    Ok(())
}
```

| Builder method | Effect |
| --- | --- |
| `.html()` | parses the text as HTML |
| `.markdown()` | parses the text as MarkdownV2 |
| `.keyboard(markup)` | puts these inline buttons on the message; `Keyboard::new()` removes them |
| `.no_preview()` | disables the link preview |

Telegram drops a message's buttons when an edit doesn't send them again. To keep them, pass the keyboard again. Only inline keyboards can go on an edited message; another markup fails before anything is sent.

The edit targets the tapped message by chat and message id, or by inline message id for a message sent through inline mode. It fails with a hint when the update isn't a tap on a message.

Telegram answers "message is not modified" when the text and buttons are the same as before. `ctx.edit` counts that as success, so drawing an unchanged screen again is harmless.

## Stopping the spinner

A tapped button shows a loading spinner until the bot answers the callback query. You don't have to: once an update that is a callback query has been handled, the package answers it without text if nothing answered it yet. That covers a tap a route handled, a conversation step or a [menu](menus.md) took, a handler that failed or panicked, and a tap nothing matched. A failure of this automatic answer is logged at debug level and ignored, since the spinner stops on its own after a while.

To show text, answer it yourself:

```rust
ctx.answer_callback().text("Saved").await?;
ctx.answer_callback().text("Are you sure?").alert().await?;
```

`ctx.answer_callback()` marks the query answered, so the automatic answer is skipped. If your answer fails, the automatic one still tries once.

Answer through `ctx.answer_callback()`, not `ctx.api().answer_callback_query(..)`. The raw call doesn't mark the query answered, so the automatic answer follows it, and Telegram rejects that second answer. It's harmless, since the rejection is only logged at debug level, but it's a wasted request.

An update the webhook answers with `503`, because its conversation or menu was busy or the cache store failed, isn't answered. Telegram sends it again, and it's answered then. See [installation](installation.md#webhook).

Tests see the automatic answer as an `answerCallbackQuery` call like any other, so a test that taps a button and asserts `assert_nothing_sent()` or a call count now sees one more call. See [testing](testing.md#buttons-and-menus).

## Testing

`tap(value)` presses the button carrying `value`:

```rust
#[laravel::test]
async fn voting_thanks_the_voter(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/poll").await;
    app.telegram().tap(Vote { poll: 7, choice: Choice::Yes }).await;

    telegram.assert_sent("editMessageText", |p| p["text"] == "You voted on poll 7. Thanks!");
}
```

See [testing](testing.md#buttons-and-menus) for which message a tap lands on, and for faking Telegram errors.

See also [menus](menus.md), [routing](routing.md) and [handlers](handlers.md).
