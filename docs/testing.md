# Testing

Feature tests post a fake update to your bot's webhook, run your real routes and handlers, and assert on what the bot sent. Nothing reaches Telegram.

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn start_welcomes_the_user(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == 1001 && p["text"] == "Welcome!");
}
```

`telegram_laravel::testing::prelude::*` brings in Laravel Rust's testing prelude, `json!`, `Telegram`, `SentCall` and the `app.telegram()` extension.

## The fake

`app.swap(Telegram::fake())` replaces the `Telegram` service with one that records every request instead of sending it, and returns it. Swap it in right after creating the application, before anything resolves `Telegram`. `Telegram::fake()` reads the registered bots from the application's configuration, so it only works inside a `#[laravel::test]`.

The fake answers `true` for methods that return a boolean, such as `answerCallbackQuery` and `sendChatAction`, and returns a message with the next `message_id` for the methods that return a message: `sendMessage` and the other send methods, the edit methods, `editMessageLiveLocation`, `stopMessageLiveLocation`, `sendGame` and `setGameScore`. The message has the request's `chat_id` and `text`. An edit keeps the edited message's `message_id`. `copyMessage` returns `{ "message_id": n }` with the next id, `copyMessages` and `forwardMessages` return one of those per entry in `message_ids`, and `sendMediaGroup` returns one message per item in `media`. Internal calls the package makes for itself, such as the `getMe` behind `telegram.username()`, are not recorded.

## Simulating updates

`app.telegram()` starts a fake update. Finish it with `text`, `callback`, `tap`, a [payment](payments.md#testing) or `update`, then `.await` it. The update goes through the real webhook route, with the bot's webhook secret, so middleware and routing run as in production. Awaiting returns the webhook's `TestResponse`.

Awaiting panics, instead of sending anything, in three cases:

- The fake isn't swapped in: `app.telegram() needs the fake. Swap it in first: let telegram = app.swap(Telegram::fake());`. Without the fake, handler errors would be silent `200`s and requests could reach Telegram.
- None of `text`, `callback`, `tap`, `pre_checkout`, `successful_payment`, `refunded_payment` or `update` was called.
- The JSON passed to `update` doesn't deserialize into `api::updates::Update`, such as a message without a `chat`. The panic shows the serde error and the update. Call `allow_errors()` to post it anyway and assert on the status, as Telegram would see it.

| Method | Effect |
| --- | --- |
| `text("/start")` | A text message. Text starting with `/` carries a `bot_command` entity. |
| `callback("vote:yes")` | A button press with this raw callback data, on a message from the bot. |
| `tap(value)` | Presses the button carrying this [typed value](buttons.md). See [buttons and menus](#buttons-and-menus). |
| `pre_checkout(payload, stars)` | A pre-checkout query for an invoice carrying this [payload](payments.md). |
| `successful_payment(payload, stars)` | A message with a `successful_payment` whose charge id is `charge-<update_id>`. |
| `refunded_payment(payload, stars)` | A message with a `refunded_payment` whose charge id is `charge-<update_id>`. |
| `membership(Membership::Blocked)` | A `my_chat_member` update about the bot. `Blocked` and `Unblocked` are for private chats: with `.chat(<group id>)` or `.topic(..)` they map to the group cases (`Removed`, say). `Added`, `Removed` and `Changed` in the group `-1001000000001`, or the `.chat(..)` you set. See [the bot's membership](routing.md#the-bots-membership). |
| `inline_query("cats")` | An inline query with this text, from the sender. See [inline mode](inline-mode.md#testing). |
| `offset("10")` | The offset of the inline query. Defaults to empty, the first page. |
| `chosen_inline_result("a1", "cats")` | The sender picked the result `a1` after typing `cats`. |
| `update(json!({ ... }))` | Sends this update as is. An `update_id` is added when it has none. |
| `from(42)` | The sender's user id. Defaults to `1001`. |
| `chat(-100)` | The chat id. Defaults to the sender's id. A negative id is a group the sender writes in. |
| `topic(5)` | Sends the message in this forum topic, which makes the chat a forum supergroup. |
| `conversation::<C>()` | Reads the saved [conversation](conversations.md) instead of sending. |
| `menu::<M>()` | Reads the saved state of a [menu](menus.md) instead of sending. |
| `bot("admin")` | Sends to this bot instead of `default`. It must be registered. |
| `update_id(500)` | Sends the update with this `update_id`. Send the same id twice to test a [duplicate update](running.md#duplicate-updates), which is handled once. Automatic ids start at 1,000,000,000, so any id below that is safe: it never collides with an update sent without one. |
| `allow_errors()` | Returns the response even when the handler failed. |
| `enqueue()` | Queues the update for [`telegram:run`](#polling) instead of posting it. |

The sender is `{ id: 1001, first_name: "Test" }` unless you call `from`. The simulated chat is a private chat, unless you pass a negative id to `chat`, which makes it a group. To test a supergroup with other details, or a channel, send the whole update with `update`:

```rust
app.telegram()
    .update(json!({
        "message": {
            "message_id": 1,
            "date": 1_700_000_000,
            "chat": { "id": -100, "type": "supergroup", "title": "Team" },
            "from": { "id": 7, "is_bot": false, "first_name": "Ada" },
            "text": "/start@default_test_bot",
            "entities": [{ "type": "bot_command", "offset": 0, "length": 23 }],
        }
    }))
    .await;
```

Under the fake, a bot's username is `<bot>_test_bot`, such as `default_test_bot` or `admin_test_bot`, unless `TELEGRAM_USERNAME` (`TELEGRAM_<NAME>_USERNAME` for named bots) is set, so address group commands to that name. A command addressed to any other name is ignored, as in production. The test environment (`APP_ENV=testing`) also gives every bot a webhook secret when none is set, and simulated updates send it, so you don't need `TELEGRAM_WEBHOOK_SECRET` in `.env.testing`.

## Assertions

| Assertion | Passes when |
| --- | --- |
| `assert_sent(method, check)` | At least one call to `method` has params the `check` accepts. |
| `assert_sent_times(method, n)` | `method` was called exactly `n` times. |
| `assert_not_sent(method)` | `method` was never called. |
| `assert_sent_in_order(&[methods])` | The methods were called in this order, with any other calls between them. |
| `assert_nothing_sent()` | No call was made. |
| `assert_approved()` | A pre-checkout query was approved. See [payments](payments.md#testing). |
| `assert_declined(reason)` | A pre-checkout query was declined with this reason. |
| `assert_answered_inline(\|params\| ..)` | Some `answerInlineQuery` had params the closure accepts. See [inline mode](inline-mode.md#testing). |
| `assert_not_answered_inline()` | No inline query was answered. |
| `sent(method)` | Returns the `Vec<SentCall>` for `method`, each with `bot`, `method` and `params`. |

The `check` receives the call's params as a `&serde_json::Value`, so compare with `p["chat_id"] == 42`. Methods are the Bot API names, in camel case: `sendMessage`, `answerCallbackQuery`.

A failing assertion lists every call made, one per line, in order, with the bot name and the params as JSON:

```text
Expected the Telegram bot to send `sendMessage` matching the check, but it wasn't sent.

Calls made:
  default: sendChatAction {"action":"typing","chat_id":1001}
  default: sendMessage {"chat_id":1001,"text":"Welcome!"}
```

When nothing was sent, the list reads `Calls made: none`.

Upload contents are not recorded, and the fake never opens the file. A file sent from a path shows up in the params as its path, so a `send_photo` with `PathBuf::from("cat.jpg")` is checked with `p["photo"]["path"] == "cat.jpg"`. A file ID or URL is the plain string: `p["photo"] == "https://example.com/cat.jpg"`.

Assertions panic with `Telegram assertions need the fake. Swap it in first: let telegram = app.swap(Telegram::fake());` when called on a `Telegram` that is not the fake.

## Conversations

`app.telegram().conversation::<C>().await` doesn't send anything. It returns the saved `C` for the builder's bot, sender and chat, or `None` when no conversation is active. It panics with a hint when a different conversation is active, naming it. Move the clock with `app.travel(61.minutes())` to test timeouts. See [conversations](conversations.md#testing).

```rust
app.telegram().text("/signup").await;
app.telegram().text("Dav").await;

let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
assert_eq!(signup.name, "Dav");
```

The test reads `signup.name`, so that field must be `pub`, or the test must sit in the conversation's module.

## Buttons and menus

`tap(value)` presses the button that carries `value`, encoded as `Button::data` and menu actions encode it:

```rust
app.telegram().text("/settings").await;
app.telegram().tap(SettingsAction::Languages).await;

telegram.assert_sent("editMessageText", |p| p["text"] == "Pick a language");
```

The fake remembers each message it sent with its buttons, and keeps them current as edits change them and deletes remove the message. A tap lands on the latest message in the builder's chat with a button carrying exactly that data, preferring one in the builder's forum topic. When no message has that button, it lands on the latest message the fake sent in the topic, then in the chat, then on message `1`. `tap` panics when the value can't be encoded, with the reason.

Only the fake's own answers change what it remembers. A message sent through a method whose result you set with `respond`, such as `respond("sendMessage", ..)`, isn't remembered, so `tap` can't find its buttons, and the same goes for edits and deletes answered through `respond` or `fail`.

`app.telegram().menu::<M>().await` doesn't send anything. It returns the state of the latest `M` menu the fake sent in the builder's bot and chat that is still open, or `None` when there is none, because it was closed, deleted or expired. It only finds menus whose message the fake remembers, and it panics when the saved state no longer fits `M`. See [menus](menus.md#testing).

```rust
let settings = app.telegram().menu::<Settings>().await.expect("the menu is open");
assert!(settings.lang == Lang::De);
```

Every callback query that nothing answered is [answered automatically](buttons.md#stopping-the-spinner) once it's handled, so the calls recorded after a `tap` or `callback` include an `answerCallbackQuery` without text. A test that presses a button and then asserts `assert_nothing_sent()`, or counts calls, sees it too:

```rust
app.telegram().callback("unknown").await;

telegram.assert_sent_times("answerCallbackQuery", 1);
```

## Faking errors

`fail` makes the fake answer a method with a Telegram error instead of a result, so you can test how the bot handles it:

```rust
telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user");
telegram.fail("editMessageText", 400, "Bad Request: message to edit not found");
```

The calls are still recorded. The failure lasts for the rest of the test, or until `respond` sets a result for the method. `telegram.fail(..)` applies to every bot. To fail one bot's calls, call it on that bot: `telegram.bot("admin").fail(..)`. A handler whose call fails returns the error as usual, which fails the test unless you call `allow_errors()`.

## Setting responses

For methods the fake doesn't know, call `respond` with the `result` the Telegram API would return. Without it, the request fails with an error that says so:

```rust
#[laravel::test]
async fn reports_the_member_count(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.respond("getChatMemberCount", json!(3));

    app.telegram().text("/members").await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "3 members");
}
```

The response must deserialize into the type the method returns, so methods that return an object, such as `getChat`, need the full JSON object. Scalar methods like `getChatMemberCount` are the easiest to fake. `respond` replaces any earlier response or failure for that method, and applies to every bot.

## Handler errors fail the test

A failing handler answers `200` in production so Telegram doesn't re-send the update. In a test it would hide the bug, so awaiting a simulated update panics when a handler returned an error or panicked, with the cause and the update:

```text
The Telegram handler failed: boom

Update: {
  "message": { ... }
}
```

To assert on the failure instead, call `allow_errors()`. The update then gets the production response:

```rust
app.telegram().text("/boom").allow_errors().await.assert_ok();
```

Other failures, such as a rejected secret, are returned as the response without panicking, so you can assert their status. A malformed update panics before it is posted, unless you call `allow_errors()`.

## Polling

To test the bot under [`telegram:run`](running.md#polling-with-telegramrun), queue updates with `enqueue()` instead of awaiting them, then run the command with `--once`. The fake answers `getUpdates` with the queued updates and forgets them once the offset confirms them, as Telegram does:

```rust
#[laravel::test]
async fn polling_answers_ping(app: Application) {
    let telegram = app.swap(Telegram::fake());
    app.telegram().text("/ping").enqueue().await;

    app.command("telegram:run --once").await.assert_successful();

    telegram.assert_sent("sendMessage", |p| p["text"] == "pong");
}
```

`enqueue()` returns the update's `update_id`. Queued and posted updates draw their ids from one increasing sequence, unless `update_id` sets one or the JSON passed to `update` has its own, so a test that does both never has an update skipped as a [duplicate](running.md#duplicate-updates). The fake reports no webhook to `getWebhookInfo`, so `telegram:run` starts. Call `respond("getWebhookInfo", json!({"url": "https://example.com/hook"}))` to test the refusal. Handler errors don't fail the test here, since the poller logs and reports them as in production.

## Pacing

The fake doesn't pace calls unless you ask it to. `Telegram::fake().paced(&app)` paces each bot's calls to Telegram's [flood limits](running.md#pacing) and retries Telegram's `429`s, as production does:

```rust
use std::time::Duration;

#[laravel::test]
async fn the_fourth_message_waits(app: Application) {
    let telegram = app.swap(Telegram::fake().paced(&app));

    app.telegram().text("/countdown").await;

    telegram.assert_sent_times("sendMessage", 4);
    telegram.assert_waited(Duration::from_secs(1));
}
```

The paced fake freezes the test application's clock, which the limits read, so a test's calls all happen at the same instant however long they take to run. A wait doesn't sleep: it moves the clock forward by its length and is recorded. Time therefore stands still for the rest of the test, unless a wait or `app.travel(..)` moves it, and the fake keeps the `app` it was given for as long as it lives. Bots with `TELEGRAM_PACING=false` stay unpaced.

| Method | Effect |
| --- | --- |
| `fail_with_retry_after(method, seconds, times)` | Makes the next `times` calls to `method` fail with Telegram's `429` and this `retry_after`. Later calls go through. Call it on `telegram.bot("admin")` to fail one bot's calls. |
| `waits()` | Returns the waits so far, in order, for pacing and for `429` retries. |
| `assert_waited(at_least)` | Passes when some wait was at least this long, and otherwise lists the waits. |

```rust
telegram.fail_with_retry_after("sendMessage", 5, 1);

app.telegram().text("/start").await;

telegram.assert_waited(Duration::from_secs(5));
telegram.assert_sent_times("sendMessage", 2);
```

A queued job that calls [`pace`](running.md#broadcasting-from-a-job), such as the `SendAnnouncement` job from [broadcasting from a job](running.md#broadcasting-from-a-job), can be run directly with `app.job(..)`. When the chat is at its limit, `pace` returns `TooManyAttempts`, which a worker turns into a release and `app.job` reports as the error:

```rust
use laravel::rate_limit::TooManyAttempts;

app.job(SendAnnouncement { chat_id: 42, text: "Hi".into() })
    .await
    .assert_failed_with::<TooManyAttempts>();
```

## Several bots

`Telegram` assertions see the calls of every bot. To assert on one bot, call the same methods on its client. They see only that bot's calls, and a failure names the bot:

```rust
#[laravel::test]
async fn admin_commands_reach_the_admin_bot(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().bot("admin").text("/stats").await;

    telegram.bot("admin").assert_sent("sendMessage", |p| p["text"] == "All good");
    telegram.bot("default").assert_nothing_sent();
}
```

Register every bot you assert on in the test application. On a name that isn't registered, such as a typo, `sent` and the assertions panic instead of passing on an empty list, and so do assertions through `Telegram`'s dereference to the `default` client when no `default` bot is registered:

```text
No Telegram bot named `typo` is registered. Registered bots: default, admin.
```

See [multiple bots](multiple-bots.md).

See also [sending](sending.md), [routing](routing.md) and [installation](installation.md) for the webhook the simulated updates use.
