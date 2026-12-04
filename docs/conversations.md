# Conversations

A conversation is a back-and-forth with one person. The bot asks, the person's next message goes to the conversation instead of the bot's usual routes, and this repeats until the conversation ends. Sign-ups, questionnaires and "answer this first" gates are conversations.

A conversation is a struct. It is saved in the cache between updates, so it survives restarts and deploys. Each update runs one step, which says what happens next.

## Defining a conversation

```rust
use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

#[derive(Default, Serialize, Deserialize)]
pub struct Signup {
    step: SignupStep,
    pub name: String,
}

#[derive(Default, Serialize, Deserialize)]
enum SignupStep {
    #[default]
    Name,
    Age,
}

impl Conversation for Signup {
    const NAME: &'static str = "signup";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let Some(text) = ctx.text() else {
            ctx.reply("Please answer with text.").await?;

            return Ok(Flow::Wait);
        };

        match self.step {
            SignupStep::Name => {
                self.name = text.to_owned();
                self.step = SignupStep::Age;
                ctx.reply("How old are you?").await?;

                Ok(Flow::Wait)
            }
            SignupStep::Age => {
                ctx.reply(format!("Thanks, {}. You're signed up.", self.name)).await?;

                Ok(Flow::End)
            }
        }
    }
}
```

The struct must be `Serialize` and `Deserialize`. Its fields are the state, and the step is one of them: keep it in a field, usually an enum, and match on it.

- `start` runs once, when the conversation begins.
- `handle` runs for each later update that reaches the conversation.
- `ended` is optional. It runs when something other than the conversation itself ends it. See [When a conversation ends](#when-a-conversation-ends).

Each step returns a `Flow`:

| Flow | Effect |
| --- | --- |
| `Flow::Wait` | Saves the struct as the step left it and waits for the next update. |
| `Flow::End` | Deletes the conversation. |
| `Flow::Pass` | Sends the update on to the bot's routes. The conversation stays as it was before this step, so changes the step made to `self` are discarded. |

`Flow::Pass` from `start` is the same as `Flow::End`.

Use `laravel::resolve::<T>().await?` inside a step to get a service, as a handler would with `Inject`.

Code in a step runs once per update that reaches it. Nothing is replayed.

The trait has three constants:

| Constant | Default | Meaning |
| --- | --- | --- |
| `NAME` | required | The name saved with the state. |
| `TIMEOUT` | one hour | How long the conversation waits for the next update. |
| `CAPTURES_EVERYTHING` | `false` | Whether commands and buttons reach the conversation. |

`NAME` is what the saved state records, so you can rename the Rust type without stranding open conversations. Keep `NAME` the same. Two conversations on one bot with the same `NAME` panic when the routes are built, with a hint.

## Registering and starting

Register the conversation on the bot, then start it:

```rust
use telegram_laravel::prelude::*;

use crate::telegram::signup::Signup;

pub fn routes(bot: &mut Bot) {
    bot.conversation::<Signup>();
    bot.command("signup", start::<Signup>);
}
```

`start::<C>` is a ready-made handler for a conversation that implements `Default`. It starts `C::default()`.

`bot.conversation::<C>()` captures the middleware registered before it, as a route does. Every `handle` and `ended` call runs behind that middleware. Where the call sits among the routes doesn't matter otherwise.

To start a conversation with a value you built, from any handler or middleware, call `ctx.start`:

```rust
pub async fn checkout(ctx: Context) -> laravel::Result<()> {
    ctx.start(Checkout::for_order(42)).await
}
```

`ctx.start` runs the conversation's `start` right away, inside the current handler, and so behind the current handler's middleware. If the person already has a conversation in this chat, it ends with `Ended::Replaced`, but only after the handler has returned without an error, because starts and ends are applied once the update has succeeded. So the new conversation's first message is sent before anything the old one's `ended` sends. The old one is replaced even when the new conversation ends at once, by returning `Flow::End` or `Flow::Pass` from `start`, and then nothing new is saved.

`ctx.start` fails with a hint, instead of panicking, when the conversation isn't registered on this bot, or when the update has no sender or no chat.

## Who a conversation belongs to

One person in one chat, and in one forum topic when the chat has topics. Two people in a group each have their own conversation. One person in two topics has two. Each bot keeps its own conversations.

Only messages and button taps (callback queries) that have a sender and a chat take part, apart from taps on a [menu](menus.md), which go to the menu. Every other update routes normally and never touches a conversation: edited messages, reactions, member changes such as a user blocking the bot, and channel posts.

While a conversation is active, that person's updates in that chat and topic go to its current step instead of the routes. There is one exception, below.

## Interrupting

A conversation gives way to the bot's commands, as in most bot frameworks:

- If the update matches a `command`, `text`, `callback` or `callback_data` route, the conversation ends and the route runs. The conversation's `ended` hook runs first, with `Ended::Interrupted`.
- `message`, `update` and fallback routes never interrupt. The conversation gets those updates, whether or not one of those routes matches.
- A route marked `ends_conversation()` interrupts like a command does.

```rust
bot.message(commands::menu)
    .when(|ctx| ctx.text() == Some("Menu"))
    .ends_conversation();
```

Taps on a [menu](menus.md) never interrupt. They go to the menu, and the conversation neither sees them nor ends, even when it captures everything. See [menus and conversations](menus.md#menus-and-conversations).

The conversation is ended and deleted before the interrupting route runs. If that route fails, the conversation stays ended. This is the one case where an error doesn't keep the saved state.

After an interruption, middleware on the interrupting route sees `ctx.conversation_active()` as `false`. A gate on that route can start its own conversation there.

### Capturing everything

A conversation that sets `CAPTURES_EVERYTHING` to `true` gets every update from the person, commands and buttons included, though not taps on a [menu](menus.md). Nothing interrupts it. It handles `/cancel` itself, if it wants one.

It can still let an update through. Returning `Flow::Pass` sends the update to the routes, and the conversation stays as it was. Passing isn't an interruption: `ended` doesn't run, even when the route is a command. This is how a questionnaire lets `/help` through and blocks `/signup`:

```rust
#[derive(Default, Serialize, Deserialize)]
pub struct Questionnaire {
    answers: Vec<String>,
}

impl Conversation for Questionnaire {
    const NAME: &'static str = "questionnaire";
    const CAPTURES_EVERYTHING: bool = true;

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("Question 1?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let Some(text) = ctx.text() else {
            ctx.reply("Please answer with text.").await?;

            return Ok(Flow::Wait);
        };

        if text == "/help" {
            return Ok(Flow::Pass);
        }

        self.answers.push(text.to_owned());

        if self.answers.len() == 3 {
            ctx.reply("Thanks!").await?;

            return Ok(Flow::End);
        }

        ctx.reply(format!("Question {}?", self.answers.len() + 1)).await?;

        Ok(Flow::Wait)
    }
}
```

## Gates

To make people answer something before anything else, write a middleware that starts the conversation until they have. The conversation sets `CAPTURES_EVERYTHING`, so commands can't skip it:

```rust
pub async fn require_profile(ctx: Context, next: Next, profiles: Inject<Profiles>) -> laravel::Result<()> {
    let Ok(user_id) = ctx.from().map(|user| user.id) else {
        return next.run(ctx).await;
    };
    let can_converse = ctx.message().is_some() || ctx.callback_data().is_some();

    if !can_converse || ctx.conversation_active().await? || profiles.has(user_id).await? {
        return next.run(ctx).await;
    }

    ctx.start(Questionnaire::default()).await
}
```

The gate only stops messages and button taps that have a sender. Middleware registered at the top also sees edits, member changes and channel posts, which can't have a conversation, so `ctx.start` would fail on each of them.

`ctx.conversation_active()` is `true` while the person's conversation is answering this update. The check matters: the gate wraps the questionnaire's own steps too, and starting a conversation that is already handling the update is an error, so without the check the gate would fail on every answer.

Register the gate before the conversation and the routes it protects:

```rust
bot.middleware(require_profile);
bot.conversation::<Questionnaire>();
bot.command("start", commands::start);
```

## Starting and ending inside a step

`ctx.start(..)` and `ctx.end_conversation()` don't touch the cache. They record what should happen, and it is applied once the handler, step or route that's running has returned without an error.

- The call beats the returned `Flow`. A step that calls `ctx.end_conversation()` and returns `Flow::Wait` ends. A step that calls `ctx.start(Checkout::default())` and returns `Flow::Wait` hands over to `Checkout`, and the old struct isn't saved again.
- With several calls in one update, the last one wins.
- A conversation that ends or hands over from its own step, or from middleware wrapping its steps, doesn't get `ended`. It chose to end, and it still has `&mut self` to clean up before it returns.
- `ctx.start` always replaces the person's current conversation, and `ended(Replaced)` runs for it, unless it is the conversation handing over from its own step. `ended` runs once the update has succeeded, after the new conversation's `start`.
- `ctx.start` sends its first message right away, but saving the new conversation waits until the update has succeeded.
- An error anywhere in the update discards every recorded start and end. The saved state stays as it was before the update, so the person can answer again. Messages already sent stay sent.
- Starting the conversation that is already handling the update, which has the same `NAME`, is an error with a hint.
- `ctx.end_conversation()` on an update that can't have a conversation does nothing.
- A [menu's](menus.md#menus-and-conversations) `tap` can call both, like a route. That's how a menu button asks for a value: it starts a conversation, which can open a fresh menu with `ctx.open(..)` when it ends.

## When a conversation ends

| Reason | When |
| --- | --- |
| `Flow::End` | The step finished. `ended` doesn't run. |
| `Ended::Interrupted` | A command, text, callback, `callback_data` or `ends_conversation()` route took over. |
| `Ended::Cancelled` | A handler called `ctx.end_conversation()`. |
| `Ended::Replaced` | Another conversation started for the same person. |

`ended` is where you tidy up. Its default does nothing:

```rust
async fn ended(&mut self, ctx: Context, reason: Ended) -> laravel::Result<()> {
    if reason == Ended::Interrupted {
        ctx.reply("Sign-up cancelled.").await?;
    }

    Ok(())
}
```

A conversation that times out ends silently. `ended` doesn't run.

## Timeouts

A conversation with no update for an hour expires. Set `TIMEOUT` to change that:

```rust
use std::time::Duration;

impl Conversation for Checkout {
    const NAME: &'static str = "checkout";
    const TIMEOUT: Duration = Duration::from_secs(10 * 60);

    // ...
}
```

Every update that reaches a conversation restarts its clock, including one the conversation passes.

## Storage and several servers

State lives in the app's cache, so whatever `CACHE_STORE` the app uses applies. The key is `telegram:conversation:{bot}:{chat_id}:{topic_id or 0}:{user_id}`, and the value is the conversation's `NAME` and its struct as JSON.

Use a store that every server can reach, such as `database` or `redis`, when the app runs on more than one server. With the in-memory store each server has its own conversations, and an update that reaches another server finds none.

A bot with no registered conversations does no extra cache work, unless a handler calls `ctx.conversation_active()`, which reads the cache.

If the cache store fails while an update takes the person's lock or loads their conversation, the webhook answers `503 Service Unavailable` and logs the error at error level, and Telegram sends the update again later. A cache outage delays updates instead of losing them. Errors from handlers and steps still answer `200`, as before.

## One update at a time

Two updates for the same person's conversation never run at once. The second waits for the first, using a cache lock named like the key with `:lock` added. The lock is held for at most 30 seconds, the length of the route timeout. An update that can't get the lock within 25 seconds is answered `503 Service Unavailable`. Telegram sends it again later, so the answer isn't lost. Under the test fake, that `503` carries the `x-telegram-laravel-error` header.

Waiting for the lock counts against the request's 30-second timeout. An update that waited 10 seconds has 20 left to run. See [slow handlers](installation.md#slow-handlers).

## Changing a struct

Saved state is JSON, with no migrations. When a deploy changes a conversation's `NAME` or fields, an open conversation might not fit any more. If the saved name isn't registered on the bot, or the JSON doesn't deserialize into the struct, the bot deletes the conversation, logs a warning naming it and the error, and routes the update normally. The person isn't stuck.

To keep open conversations across a change, add fields with `#[serde(default)]` and avoid renaming or removing the ones in use.

## Testing

Conversations need no setup in tests. They use the cache, which tests keep in memory and empty per test, and `app.travel` moves cache expiry.

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn signing_up_asks_for_name_then_age(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.telegram().text("Dav").await;

    let signup = app.telegram().conversation::<Signup>().await.expect("signup is active");
    assert_eq!(signup.name, "Dav");
    telegram.assert_sent("sendMessage", |p| p["text"] == "How old are you?");

    app.telegram().text("30").await;
    assert!(app.telegram().conversation::<Signup>().await.is_none());
}
```

`conversation::<C>()` reads the saved state for the update builder's bot, sender and chat. It uses the same defaults as sending, so it finds the person sending as `from` in `chat`. It returns `None` when nothing is saved, and panics with a hint when a different conversation is active, naming it. Fields you read in a test need to be visible to it, so make those fields `pub`, as `Signup` does with `name`, or keep the test in the same module.

To test a timeout, travel past it:

```rust
#[laravel::test]
async fn the_signup_expires_after_an_hour(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/signup").await;
    app.travel(61.minutes());

    assert!(app.telegram().conversation::<Signup>().await.is_none());
}
```

Use `.chat(-100)` for a group, and `.topic(5)` for a forum topic, to test that people don't share conversations. Errors in steps fail the test with the same message as handler errors. See [testing](testing.md).

See also [routing](routing.md), [middleware](middleware.md) and [handlers](handlers.md).
