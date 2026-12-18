---
name: telegram-laravel
description: "Builds Telegram bots with the telegram-laravel package: routes, handlers, Context, conversations, menus and buttons, payments, files, sending, and testing with Telegram::fake. Use when adding or changing anything under the bot's routes or Telegram features."
---

# Building Telegram Bots with telegram-laravel

## 1. Consult the Installed Docs

The `telegram-laravel` crate bundles its Markdown documentation for the exact version this application depends on. Read the relevant guide before using or changing a package API, and never guess from other Telegram frameworks (teloxide, grammY, Nutgram). This skill only sketches the patterns; the docs have the rules and edge cases.

Locate the docs directory:

```sh
.agents/skills/telegram-laravel/scripts/docs-path.sh
```

The script needs `sh` and `python3`. Without them, the docs are the `docs/` directory of the crate under `~/.cargo/registry/src/*/telegram-laravel-*`.

| Topic | Guide |
| --- | --- |
| Setup, `.env` variables, the webhook route, slow handlers | `installation.md` |
| Commands, messages, callbacks, `when`, order, the command menu | `routing.md` |
| Handler signatures, `Context`, replying, the raw Bot API | `handlers.md` |
| Middleware, `ctx.set` / `ctx.get` | `middleware.md` |
| Typed button data, keyboards, editing the tapped message | `buttons.md` |
| Menus: one message whose screens change as the person taps | `menus.md` |
| Conversations: multi-step exchanges, gates, interruptions | `conversations.md` |
| Telegram Stars invoices, pre-checkout, delivery, refunds | `payments.md` |
| Finding and downloading files people send | `files.md` |
| Answering `@yourbot query`, chosen inline results | `inline-mode.md` |
| The `Telegram` service outside handlers, errors, pacing | `sending.md` |
| Notifications over Telegram: TelegramChannel, TelegramMessage | `notifications.md` |
| Polling, the webhook, console commands, flood limits, duplicate updates | `running.md` |
| More than one bot | `multiple-bots.md` |
| Simulated updates, the fake, assertions | `testing.md` |

Laravel Rust itself (container, queues, cache, storage, config) is documented in the `laravel-rust` crate: use the `writing-laravel-rust-apps` skill for it.

## 2. Where Things Live

| Thing | Location |
| --- | --- |
| The provider | `src/app.rs`: `providers.add(TelegramServiceProvider::routes(routes::telegram::routes));` |
| Routes and middleware registration | `src/routes/telegram.rs` (`pub fn routes(bot: &mut Bot)`) |
| Handlers | `src/telegram/`, one module per domain (`src/telegram/shop.rs`, `src/telegram/settings.rs`) |
| Conversations, menus, `CallbackData` and `Payload` types | In the module of the handlers that use them |
| Telegram middleware | `src/telegram/middleware.rs` |
| Code that sends outside an update (jobs, commands) | Where the framework puts it (`src/jobs/`, `src/console/`), using `Inject<Telegram>` |
| Feature tests | `tests/`, by domain (`tests/telegram.rs`, or `tests/shop.rs` as it grows) |

Declare `src/telegram/` with `pub mod telegram;` in `src/lib.rs` (or `mod telegram;` in `src/main.rs` if there is no `lib.rs`), next to `pub mod routes;`, and each handler module in `src/telegram/mod.rs`. Start route files and handler modules with `use telegram_laravel::prelude::*;`. Every Bot API type and method is under `telegram_laravel::api` (frankenstein, re-exported).

## 3. Core Patterns

Check sibling handlers and the route file first, and follow what the bot already does.

**Routes and handlers.** A handler takes `Context` first, then up to 8 `Inject<T>` services, and returns `laravel::Result<()>`. Routes are tried in registration order; the fallback is tried last.

```rust
pub fn routes(bot: &mut Bot) {
    bot.middleware(remember_user);

    bot.command("start", commands::start).description("Start the bot");
    bot.message(cards::store).when(|ctx| ctx.text().is_some_and(is_card_number));
    bot.fallback(commands::help).when(|ctx| ctx.message().is_some());
}

pub async fn start(ctx: Context) -> laravel::Result<()> {
    ctx.reply(format!("Hi {}!", ctx.from()?.first_name)).await?;

    Ok(())
}
```

Keep handlers short: reply, then hand slow work to a queued job. A webhook request has 30 seconds, and Telegram resends an update that fails.

**Middleware.** A middleware is `async fn(ctx: Context, next: Next) -> laravel::Result<()>`, then up to 8 `Inject<T>` arguments. It calls `next.run(ctx).await` to go on; returning without calling it stops the update. `ctx.set(value)` shares a value with later handlers, which read it with `ctx.get::<T>()?`.

**Buttons.** Put a typed value on a button instead of a hand-built string. A `CallbackData` type derives `Serialize` and `Deserialize` and sets a short `CallbackData::PREFIX` (no `:`). Build buttons with `Button::data`, send them with `ctx.reply(..).keyboard(keyboard)` and route taps with `bot.callback_data(handler)`. The handler takes the decoded value after `Context`, and its type picks the route. Never change a `PREFIX`, rename a variant or reorder fields: old buttons stay in chats (`buttons.md`, "Changing a type").

```rust
pub async fn ask(ctx: Context) -> laravel::Result<()> {
    let keyboard = Keyboard::new().row([Button::data("Yes", Vote::Yes), Button::data("No", Vote::No)]);
    ctx.reply("Ship it?").keyboard(keyboard).await?;

    Ok(())
}

pub async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
    let answer = match vote {
        Vote::Yes => "Shipping it.",
        Vote::No => "Holding it.",
    };

    ctx.edit(answer).await
}
```

Edit the tapped message with `ctx.edit(text)`. The edit drops the message's buttons unless you pass them again with `.keyboard(..)`.

**Menus.** For a message whose text and buttons change in place (settings, pickers), implement `Menu::render` and `Menu::tap`, register it with `bot.menu::<M>()`, and open it with the ready-made `open::<M>` handler (which needs `M: Default`) or `ctx.open(value)`. Its state is saved in the cache, so derive `Serialize` and `Deserialize`. `tap` returns `MenuFlow::Stay` to redraw, or `MenuFlow::Close` to remove the buttons.

```rust
use serde::{Deserialize, Serialize}; // serde with the "derive" feature

#[derive(Default, Serialize, Deserialize)]
pub struct Counter {
    count: u32,
}

#[derive(Serialize, Deserialize)]
pub enum CounterAction {
    Add,
}

impl CallbackData for CounterAction {
    const PREFIX: &'static str = "counter";
}

impl Menu for Counter {
    const NAME: &'static str = "counter";
    type Action = CounterAction;

    fn render(&self) -> View<CounterAction> {
        View::new(format!("Count: {}", self.count)).row([action("+1", CounterAction::Add)])
    }

    async fn tap(&mut self, _ctx: Context, action: CounterAction) -> laravel::Result<MenuFlow> {
        match action {
            CounterAction::Add => self.count += 1,
        }

        Ok(MenuFlow::Stay)
    }
}
```

**Conversations.** For "ask, wait for the answer, ask again", implement `Conversation::start` and `Conversation::handle`, each returning `Flow::Wait`, `Flow::End` or `Flow::Pass`. Register it with `bot.conversation::<C>()`, and begin it with the ready-made `start::<C>` handler (which needs `C: Default`) or `ctx.start(value)`. Keep the step in a field, usually an enum. Commands and button routes interrupt a conversation unless it sets `Conversation::CAPTURES_EVERYTHING`; implement the optional `Conversation::ended` to react when it stops without `Flow::End`.

```rust
#[derive(Default, Serialize, Deserialize)]
pub struct Signup {
    step: Step,
    name: String,
}

#[derive(Default, Serialize, Deserialize)]
enum Step {
    #[default]
    Name,
    Email,
}

impl Conversation for Signup {
    const NAME: &'static str = "signup";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let text = ctx.text().unwrap_or_default();

        match self.step {
            Step::Name => {
                self.name = text.to_owned();
                self.step = Step::Email;
                ctx.reply("And your email?").await?;
                Ok(Flow::Wait)
            }
            Step::Email => {
                ctx.reply(format!("Thanks, {}!", self.name)).await?;
                Ok(Flow::End)
            }
        }
    }
}
```

**Sending outside a handler.** Ask for the `Telegram` service with `Inject<Telegram>`. It dereferences to the `default` bot's client; `telegram.bot("admin")` picks another. Import `telegram_laravel::api::AsyncTelegramApi` to call Bot API methods.

**Notifications.** `TelegramChannel` sends a Laravel notification to a chat. A notification method marked `#[via(TelegramChannel)]` returns a `TelegramMessage` (`text`, or `photo`, `document` and the other file constructors with a URL or file ID, never a disk path; options `.html()`, `.markdown()`, `.keyboard(..)`, `.silent()`, `.bot("admin")`). The notifiable implements `Receives<TelegramChannel>`, returning the `ChatId` or `None` to skip. Test with `notification::fake()` and `sent.message::<TelegramChannel>()` (`notifications.md`).

```rust
#[notification]
impl InvoicePaid {
    #[via(TelegramChannel)]
    fn telegram(&self, _user: &User) -> TelegramMessage {
        TelegramMessage::text("Your invoice is paid.")
    }
}

impl Receives<TelegramChannel> for User {
    fn route(&self) -> Option<ChatId> {
        self.telegram_chat_id.map(ChatId::from)
    }
}
```

**Errors.** Check what Telegram meant with the `TelegramError` trait (in the prelude) instead of matching description strings: `is_blocked()`, `is_unreachable()`, `is_rate_limited()` and `retry_after()`, and the rest in `sending.md`.

```rust
match ctx.reply("Your order shipped").await {
    Ok(_) => {}
    Err(error) if error.is_unreachable() => tracing::info!("the chat can't be reached"),
    Err(error) => return Err(error),
}
```

**Payments.** Only Telegram Stars. Implement `Payload` for what is sold (with its own `Payload::PREFIX`), send it with `ctx.invoice(title, description, &payload, stars)`, check it with `bot.pre_checkout(check)` (return `Err(decline("Sold out"))` to refuse), and deliver it with `bot.paid(deliver)`; both handlers take the decoded payload after `Context`. Grant only in the `paid` route, keyed on `ctx.payment()?.telegram_payment_charge_id` so a resent update can't grant twice. Register `/paysupport`.

**Files.** `ctx.file()` returns `Option<FileRef>`: the file in a message (the largest photo size), or `None` when there is none. Then `ctx.download(&file.id)` fetches its bytes, up to Telegram's 20 MB. Store them with the framework's storage. To send one, `ctx.reply_photo(file)` (also `reply_document`, `reply_video`, `reply_audio`, `reply_voice`, `reply_animation`) takes a `&str` or `String` that is a file id or URL, or a `&Path` or `PathBuf` that uploads from disk, and chains `.caption(..)`, `.html()`, `.keyboard(..)` and `.silent()`. Outside a handler, the same sends are `photo`, `document` and the rest on a client (`sending.md`).

```rust
ctx.reply_photo("https://example.com/cat.jpg").caption("A cat").await?;
```

**Reply keyboards.** `ReplyKeyboard` replaces the person's own keyboard, and pressing a button sends its label as a message. Route the label with `bot.text("⚙️ Settings", handler)`, an exact match on the trimmed text that ends a conversation. Take the keyboard away with `ReplyKeyboard::remove()`.

```rust
let keyboard = ReplyKeyboard::new().row(["⚙️ Settings", "❓ Help"]).resize();
ctx.reply("What next?").keyboard(keyboard).await?;
ctx.reply("Done").keyboard(ReplyKeyboard::remove()).await?;
```

**Membership.** `bot.membership(handler)` hears that the bot was blocked, unblocked, added to or removed from a chat. The handler takes a `Membership` after `Context`; keep a `_` arm, and never reply to `Membership::Blocked`.

```rust
pub async fn membership(ctx: Context, change: Membership) -> laravel::Result<()> {
    match change {
        Membership::Blocked => tracing::info!("blocked by {}", ctx.chat_id()?),
        _ => {}
    }

    Ok(())
}
```

**Inline mode.** `bot.inline_query(handler)` answers `@yourbot query`: read the text with `ctx.inline_query()` and answer with `ctx.answer_inline(results)`, which takes `InlineResult`s and `.cache_time(..)`, `.personal()` and `.next_offset(..)`. Inline updates have no chat, so `ctx.reply` doesn't work there. Turn inline mode on in BotFather (`inline-mode.md`).

```rust
pub async fn search(ctx: Context) -> laravel::Result<()> {
    let query = ctx.inline_query().unwrap_or_default();

    if query.is_empty() {
        return ctx.answer_inline(Vec::<InlineResult>::new()).await;
    }

    let result = InlineResult::article("1", query, query).description("Tap to send");

    ctx.answer_inline([result]).cache_time(60).await
}
```

**Configuration.** The token and secrets come from `.env` (`TELEGRAM_TOKEN`, `TELEGRAM_WEBHOOK_SECRET`; `TELEGRAM_<NAME>_*` for named bots). Handlers can't take `Section<T>` arguments; read app settings with `laravel::config().section::<T>()`.

## 4. Testing

Test the bot's behaviour, not the package: send the updates a person would and assert what the bot sent and stored. Don't test routing order, pacing or the webhook's status codes. See `testing.md`.

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn start_greets_the_user(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/start").await;

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == 1001 && p["text"] == "Hi Test!");
}
```

- Swap the fake in first, with `app.swap(Telegram::fake())`, and keep the handle.
- `app.telegram()` builds an update: `.text("/start")`, `.tap(value)` for a typed button or menu action, `.callback("raw")`, `.pre_checkout(payload, stars)`, `.successful_payment(payload, stars)`, `.membership(Membership::Blocked)`, `.inline_query("cats")`, `.update(json!({ .. }))`. `.from(42)`, `.chat(-100)` and `.bot("admin")` change who and where.
- Assert with `assert_sent(method, check)`, `assert_sent_times`, `assert_not_sent`, `assert_nothing_sent`, and `assert_approved` / `assert_declined` for payments, and `assert_answered_inline(|p| ..)` / `assert_not_answered_inline()` for inline answers. Methods are Bot API names: `sendMessage`, `editMessageText`.
- Read saved state with `app.telegram().conversation::<C>().await` and `app.telegram().menu::<M>().await`.
- Make Telegram fail with `telegram.fail("sendMessage", 403, "Forbidden: bot was blocked by the user")`, give a file's bytes with `telegram.file(id, bytes)`, and move time with `app.travel(61.minutes())`.
- A handler error fails the test with its message; add `.allow_errors()` to assert on the failure instead. A tapped button gets an automatic `answerCallbackQuery`, which counts as a sent call.

## 5. Operating

| Task | Command |
| --- | --- |
| Run the bot by polling (no public URL needed) | `laravel telegram:run` |
| Point Telegram at the webhook under `APP_URL` | `laravel telegram:webhook:set` |
| Show or remove the webhook | `laravel telegram:webhook:info`, `laravel telegram:webhook:remove` |
| Send the command menu from `.description(..)` | `laravel telegram:commands:sync` |
| Update this skill after upgrading the crate | `laravel telegram:install --force` |

A bot polls or uses the webhook, not both. Never print, log or commit a bot token or webhook secret: they live in `.env` only.
