# Routing

Routes connect updates to [handlers](handlers.md). Declare them in the route function you gave `TelegramServiceProvider::routes`, usually `src/routes/telegram.rs`:

```rust
use telegram_laravel::prelude::*;

use crate::telegram::{admin, cards, commands, middleware::{admin_only, auth}};

pub fn routes(bot: &mut Bot) {
    bot.middleware(auth);

    bot.command("start", commands::start);
    bot.command("cards", cards::index);
    bot.callback("cards:", cards::show);
    bot.message(cards::store).when(|ctx| ctx.text().is_some_and(|text| text.parse::<u32>().is_ok()));

    bot.middleware(admin_only).group(|bot| {
        bot.command("stats", admin::stats);
    });

    bot.fallback(commands::help);
}
```

`telegram_laravel::prelude` brings in `Bot`, `Context`, `Next`, `Telegram` and `Inject`, along with `ReplyKeyboard`, `KeyButton`, `Membership`, `InlineResult` and the types for [buttons](buttons.md), [menus](menus.md) and [conversations](conversations.md).

## Routes

| Method | Matches |
| --- | --- |
| `bot.command("start", h)` | a new message whose text is `/start`, `/start args` or `/start@this_bot args` |
| `bot.message(h)` | a new message that isn't a command, for this bot or any other |
| `bot.text("⚙️ Settings", h)` | a new message whose text, trimmed, is exactly `⚙️ Settings`. See [reply keyboards](buttons.md#reply-keyboards). |
| `bot.callback("cards:", h)` | a callback query whose data starts with `cards:` |
| `bot.callback_data(h)`, where `h` takes a `Vote` | a callback query whose data has `Vote`'s prefix and decodes as a `Vote`. See [buttons](buttons.md). |
| `bot.pre_checkout(h)`, where `h` takes an `Order` | a pre-checkout query whose invoice payload decodes as an `Order`. See [payments](payments.md). |
| `bot.paid(h)`, where `h` takes an `Order` | a message with a `successful_payment` whose payload decodes as an `Order` |
| `bot.refunded(h)`, where `h` takes an `Order` | a message with a `refunded_payment` whose payload decodes as an `Order` |
| `bot.membership(h)`, where `h` takes a `Membership` | a `my_chat_member` update: the bot was blocked, unblocked, added to or removed from a chat. See [the bot's membership](#the-bots-membership). |
| `bot.inline_query(h)` | an inline query: someone typing `@yourbot text` in any chat. See [inline mode](inline-mode.md). |
| `bot.chosen_inline_result(h)` | a person picking one of the bot's inline results. See [inline mode](inline-mode.md#chosen-results). |
| `bot.update(h)` | an update of any kind, except pre-checkout queries, payment messages, and `my_chat_member` updates, inline queries and chosen inline results when the bot has a route for them |
| `bot.fallback(h)` | an update no other route matched, except pre-checkout queries, payment messages, and `my_chat_member` updates, inline queries and chosen inline results when the bot has a route for them |

Pre-checkout queries and payment messages only ever reach the payment routes, before menus and conversations. See [where payment updates go](payments.md#where-payment-updates-go).

Each method returns the `Route`, so you can chain `.when(...)` onto it. `.ends_conversation()` and `.description(..)` chain the same way:

| Route method | Effect |
| --- | --- |
| `.when(predicate)` | Narrows the route. See below. |
| `.ends_conversation()` | When the route matches, it ends the person's [conversation](conversations.md) and runs, the way a command or callback route does. |
| `.description("Start the bot")` | Lists a command in the bot's [command menu](#the-command-menu). |

A person in a conversation has their messages and button taps go to the conversation first. A matching `command`, `text`, `callback` or `callback_data` route, or one marked `ends_conversation()`, ends the conversation and runs. A `message`, `update` or fallback route doesn't run for that update: the conversation answers it instead, unless it passes the update on with [`Flow::Pass`](conversations.md#capturing-everything). See [conversations](conversations.md).

## Matching rules

- `command` and `message` match only `Update.message`, which is a new message in a private chat or a group. Edited messages, channel posts and business messages aren't matched, so editing an old `/start` message doesn't run the command again. To handle those, use `bot.update(h).when(...)` and look at `ctx.update()`.
- A command is the first whitespace-delimited word of the message's text, starting with `/`. Pass the name without the slash. Command names are case-sensitive: `command("start")` matches `/start` but not `/Start` or `/started`.
- Registering a command name that is empty, starts with `/`, or contains `@` or whitespace panics when the routes are built, with a hint. `command("/start")` and `command("start@my_bot")` are mistakes: pass `"start"`.
- A caption is never a command. A photo captioned `/start` matches `message`, not `command`.
- `/start@this_bot` matches when the name after `@` equals the bot's username, ignoring case.
- A command addressed to another bot, such as `/start@other_bot`, is ignored: it matches no `command` route and no `message` route. Only `update` routes and the fallback see it. The same goes for every addressed command while the bot's username is unknown.
- Text that starts with `/` is always a command, so `bot.message(h)` doesn't see `/unknown`. Register a `fallback` to answer unknown commands.
- `ctx.command_args()` is the text after the command word, trimmed. It is `None` when nothing follows, so `/start`, `/start   ` and `/start@this_bot` have no arguments, and `/start a b` has `a b`. The arguments may start on the next line.
- A `text` route matches a message whose text, trimmed, equals the registered text. The match is case-sensitive and is against the whole text, so `"Help"` doesn't match `help` or `Help me`. A caption doesn't count. Routes with the same text are tried in registration order, so `.when(..)` can tell them apart. A `message` route doesn't see a message that any `text` route on the bot claims, even when that route's `.when(..)` rejects it. Registering a `text` route with empty or whitespace-only text panics when the routes are built.
- A `callback` route matches when the query's data starts with the prefix, and `ctx.callback_data()` is the rest, which can be an empty string. A callback query without data never matches. An empty prefix, `callback("", h)`, matches every callback query that has data.
- A `callback_data` route matches data that is its type's `PREFIX` or starts with `PREFIX:`, and only when the data decodes. Data that doesn't decode, such as an old button from before the type changed, goes on to later routes and the fallback, with a debug log naming the type and the error. `ctx.callback_data()` is the text after `PREFIX:`, and the handler receives the decoded value.
- `update` and `fallback` match anything, including updates that have no sender or no chat, such as channel posts, anonymous poll answers or reaction counts. Middleware that runs before them, such as middleware registered at the top of the route file, should tolerate that instead of failing with `ctx.from()?`:

```rust
pub async fn remember_user(ctx: Context, next: Next) -> laravel::Result<()> {
    if let Ok(user) = ctx.from() {
        ctx.set(DemoUser { name: user.first_name.clone() });
    }

    next.run(ctx).await
}
```

A fallback with no condition also sees updates that aren't messages, such as the `my_chat_member` update Telegram sends when a user blocks the bot (only when the bot has no `bot.membership(..)` route, see [the bot's membership](#the-bots-membership); likewise inline queries reach it only without a `bot.inline_query(..)` route). Replying to that one fails with "Forbidden: bot was blocked by the user". Limit a fallback that replies to messages:

```rust
bot.fallback(commands::help).when(|ctx| ctx.message().is_some());
```

## The bot's membership

Telegram sends a `my_chat_member` update when a person blocks or unblocks the bot, or when the bot is added to or removed from a group or channel. `bot.membership(h)` runs `h` for it, and the handler's second parameter is a `Membership`:

| Value | When |
| --- | --- |
| `Blocked` | In a private chat, the person blocked the bot. |
| `Unblocked` | In a private chat, the person unblocked the bot. |
| `Added` | The bot joined a group, supergroup or channel. |
| `Removed` | The bot left, or was removed from, a group, supergroup or channel. |
| `Changed` | Anything else, such as the bot's rights changing in a group. |

```rust
bot.membership(members::changed);

async fn changed(ctx: Context, change: Membership) -> laravel::Result<()> {
    let chat = ctx.chat_id()?;

    match change {
        Membership::Blocked => people::deactivate(chat).await?,
        Membership::Unblocked => people::activate(chat).await?,
        _ => {}
    }

    Ok(())
}
```

`Membership` is `#[non_exhaustive]`, so keep a `_` arm. Don't reply to a `Blocked` update: Telegram refuses with "Forbidden: bot was blocked by the user".

- A bot with a membership route sends `my_chat_member` updates to its membership routes only, before menus and conversations. `update` routes and the fallback no longer see them, and an update no membership route matches, such as one `.when(..)` rejects, is ignored. A bot without a membership route keeps the old behaviour: `update` routes and the fallback see them.
- Membership updates never reach [conversations](conversations.md), so they don't end one, and `.ends_conversation()` has no effect.
- `chat_member` updates, about other people in a chat, aren't membership updates, and need `bot.update(h).when(..)`.
- In a test, `app.telegram().membership(Membership::Blocked).await` sends the update. See [testing](testing.md).

## Order

Routes are tried in the order they're registered, and the first match runs. Only one route runs per update. The fallback is always tried last, wherever you register it, so a specific route registered after it still wins. When nothing matches and there's no fallback, the update is ignored, though a callback query still gets the [automatic answer](buttons.md#stopping-the-spinner) that stops its spinner. A bot has at most one fallback: registering a second one panics.

Taps on a [menu](menus.md) come before all of this. A callback query whose data has a menu's prefix goes to that menu before any route is tried, so a catch-all registered earlier, such as `bot.update(h)` or `bot.callback("", h)`, can't take it. Typed `callback_data` routes are ordinary routes and keep their place in the order.

## Filtering with `when`

`.when(predicate)` narrows a route. The route only matches when its kind matches and the predicate returns `true`. The predicate gets the `Context` and sees `ctx.command_args()` and `ctx.callback_data()` for that route. Calling `when` more than once requires every predicate to be `true`:

```rust
bot.message(cards::store).when(|ctx| ctx.text().is_some_and(is_card_number));
bot.callback("cards:", cards::show).when(|ctx| ctx.callback_data() != Some(""));
```

A predicate is a plain closure, not an `async` one. Do slow work, such as database queries, in the handler or in [middleware](middleware.md) instead.

## Middleware scope

Each route runs behind the middleware that was registered before it. A route captures the middleware stack as it was when the route was registered, so later middleware doesn't affect it:

```rust
bot.command("help", commands::help);   // no auth

bot.middleware(auth);          // every route registered below

bot.command("cards", cards::index);    // auth
bot.fallback(commands::help);          // auth (registered after it)
```

`bot.middleware(m)` returns a `MiddlewareScope`. Dropping it, as above, appends the middleware to every route registered after it. Calling `.group(...)` on it applies the middleware only to the routes registered inside the closure, and it ends with the closure:

```rust
bot.middleware(admin_only).group(|bot| {
    bot.command("stats", admin::stats);
    bot.command("ban", admin::ban);
});

bot.command("start", commands::start); // not behind admin_only
```

Groups nest, and middleware runs outermost first, as [middleware](middleware.md) describes. Middleware runs only for updates that matched a route, including the fallback. The fallback is *tried* last but *captures* middleware where it is registered, like any route, so register it after the middleware it needs.

## The command menu

Telegram shows a bot's command menu when a person types `/`. Describe a command to list it there:

```rust
bot.command("start", commands::start).description("Start the bot");
bot.command("cards", cards::index).description("Show your cards");
bot.command("debug", admin::debug);
```

Then send the menu to Telegram:

```shell
laravel telegram:commands:sync
```

Commands without a description, such as `debug`, still work but stay out of the menu. The menu lists commands in the order they're registered. Calling `description` again on the same route replaces the text, and calling it on a route that isn't a command panics. Describe a command registered more than once, such as with different `when` conditions, on one of its routes only: the menu lists each name once, and `telegram:commands:sync` refuses a name described twice. See [running a bot](running.md#the-command-menu) for the command's flags and the checks it makes.

## Commands addressed to a bot

In a group chat, Telegram sends `/start@this_bot` when a user picks a command from the menu. The webhook compares the name after `@` with the bot's username, which is `TELEGRAM_USERNAME` when set, and otherwise one `getMe` call that is remembered. Only addressed commands need the username, so bots whose users never see `@` don't make the call. Without a known username, an addressed command is treated as addressed to another bot: it matches no `command` or `message` route. Setting `TELEGRAM_USERNAME` avoids the extra request. See [sending](sending.md) for `telegram.username()`.

See [testing](testing.md) to simulate updates and assert on what your routes send.
