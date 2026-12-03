# Menus

A menu is one message whose text and buttons change in place as the person taps. Settings screens, pickers and small wizards are menus. Its state is a struct, saved in the cache between taps, and every screen is drawn from that state, so the message always shows what is saved.

Menus build on [typed button data](buttons.md). For buttons that anyone can tap, such as a poll in a group, use plain typed buttons instead: a menu belongs to the person who opened it.

## Defining a menu

```rust
use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

#[derive(Default, Serialize, Deserialize)]
pub struct Settings {
    pub lang: Lang,
    pub notifications: bool,
    screen: Screen,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    En,
    De,
}

impl Lang {
    fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
enum Screen {
    #[default]
    Main,
    Languages,
}

#[derive(Serialize, Deserialize)]
pub enum SettingsAction {
    Languages,
    Pick(Lang),
    ToggleNotifications,
    Back,
    Done,
}

impl CallbackData for SettingsAction {
    const PREFIX: &'static str = "settings";
}

impl Menu for Settings {
    const NAME: &'static str = "settings";

    type Action = SettingsAction;

    fn render(&self) -> View<SettingsAction> {
        let pick = |lang: Lang| {
            let mark = if lang == self.lang { "✓ " } else { "" };
            action(format!("{mark}{}", lang.name()), SettingsAction::Pick(lang))
        };

        match self.screen {
            Screen::Main => View::new(format!(
                "Language: {}\nNotifications: {}",
                self.lang.name(),
                if self.notifications { "on" } else { "off" },
            ))
            .row([action("Change language", SettingsAction::Languages)])
            .row([action("Notifications", SettingsAction::ToggleNotifications)])
            .row([action("Done", SettingsAction::Done)]),
            Screen::Languages => View::new("Pick a language")
                .row([pick(Lang::En), pick(Lang::De)])
                .row([action("Back", SettingsAction::Back)]),
        }
    }

    async fn tap(&mut self, _ctx: Context, action: SettingsAction) -> laravel::Result<MenuFlow> {
        match action {
            SettingsAction::Languages => self.screen = Screen::Languages,
            SettingsAction::Pick(lang) => {
                self.lang = lang;
                self.screen = Screen::Main;
            }
            SettingsAction::ToggleNotifications => self.notifications = !self.notifications,
            SettingsAction::Back => self.screen = Screen::Main,
            SettingsAction::Done => return Ok(MenuFlow::Close),
        }

        Ok(MenuFlow::Stay)
    }
}
```

The struct must be `Serialize` and `Deserialize`. Its fields are the state, and the screen being shown is one of them.

- `render` draws the current state: the text, and rows of buttons. Picking a language marks the current one with "✓ " and returns to the main screen.
- `tap` runs when the person taps one of the menu's buttons, with the button's action, and returns what happens next.
- `Action` is the [typed button data](buttons.md) the menu's buttons carry, usually an enum. Its `PREFIX` belongs to the menu on the bot.

| Constant | Default | Meaning |
| --- | --- | --- |
| `NAME` | required | The name saved with the state. Give each menu of a bot its own. |
| `TIMEOUT` | one hour | How long the menu waits for the next tap before it's forgotten. |

`NAME` is what the saved state records, so you can rename the Rust type without stranding open menus. Two menus on one bot with the same `NAME` panic when the routes are built, with a hint.

### Views

`View::new(text)` starts a screen. `.html()` or `.markdown()` reads the text as HTML or MarkdownV2, and each `.row([..])` adds a row of buttons:

| Button | Tapping it |
| --- | --- |
| `action(text, value)` | runs `tap` with `value` |
| `MenuButton::url(text, url)` | opens the link |

A `View<A>` only takes buttons carrying `A`, the menu's own action, so a menu can't show another type's buttons by mistake. A value that can't be encoded, such as one over 64 bytes, fails before anything is sent, as [buttons](buttons.md#keyboards) describes.

### What happens after a tap

| MenuFlow | Effect |
| --- | --- |
| `MenuFlow::Stay` | Draws the message again from `render`, then saves the state. |
| `MenuFlow::Close` | Removes the buttons, keeping the last text, then forgets the state. |
| `MenuFlow::Delete` | Deletes the message, then forgets the state. |

For `Stay`, the message is edited before the state is saved, so an edit that fails leaves the old state matching the old screen. Telegram's "message is not modified", for a screen that didn't change, counts as success. If the message is gone, because it was deleted or is too old to edit, the menu is treated as closed: its state is forgotten and there's no error. Any other failed edit leaves the state as it was and is handled like a handler error. If saving fails after the edit succeeded, the error is logged at error level, and the next tap starts from the state before this one.

`Close` and `Delete` forget the state even when the message is already gone.

## Registering and opening

Register the menu on the bot, then open it:

```rust
use telegram_laravel::prelude::*;

use crate::telegram::settings::Settings;

pub fn routes(bot: &mut Bot) {
    bot.menu::<Settings>();
    bot.command("settings", open::<Settings>);
}
```

`open::<M>` is a ready-made handler for a menu that implements `Default`. It opens `M::default()`.

`bot.menu::<M>()` captures the middleware registered before it, as a route does. Every `tap` runs behind that middleware. It also claims the action's `PREFIX`, so a `callback_data` route or another menu with the same prefix panics when the routes are built.

To open a menu with a value you built, from any handler, conversation step or middleware, call `ctx.open`:

```rust
pub async fn settings(ctx: Context, users: Inject<Users>) -> laravel::Result<()> {
    let user = users.find(ctx.from()?.id).await?;

    ctx.open(Settings::for_user(&user)).await
}
```

`ctx.open` sends a new message drawn from `render`, in the update's chat and forum topic, then saves the state keyed by that message. It fails with a hint when the menu isn't registered on this bot, or when the update has no sender or no chat.

The person can open as many menus as they like, in any chats. Each message is its own menu with its own state, so opening `/settings` twice gives two menus that change independently.

## Taps

A tap is a callback query whose data has a registered menu's `PREFIX`. Menus are matched before any route, so an earlier catch-all, such as `bot.update(..)`, `bot.callback("", ..)` or an overlapping raw prefix, can't take their taps. Typed `callback_data` routes keep their registration order among the routes.

Inside `tap`, `ctx` works as in a handler. `ctx.answer_callback().text(..)` shows a notification; otherwise the spinner is [stopped automatically](buttons.md#stopping-the-spinner). `ctx.data::<SettingsAction>()` and `ctx.callback_data()` work too, though `tap` already has the action.

An error in `tap` leaves the state and the message as they were, and is handled like any handler error: logged, reported and answered `200` in production, and failing the test under the fake.

### Whose menu it is

A menu belongs to the person who opened it: the sender of the update that called `ctx.open`. A tap from anyone else, such as another member of a group, is answered with "This isn't your menu." and changes nothing, even when its data doesn't decode: the state, the message and the clock stay as they were.

### Expired menus

A menu that gets no tap for `TIMEOUT` is forgotten. Only an owner's tap that returns `MenuFlow::Stay` saves the state, and so restarts the clock; a tap from someone else, a failing tap or one blocked by middleware doesn't. A tap on a menu whose state is gone, because it expired or was closed elsewhere, is answered with "This menu has expired." and the message's buttons are removed.

The same happens, with a warning in the log, when the saved state no longer fits: it was saved by a menu that is no longer registered under that `NAME`, or a deploy changed the struct so the JSON no longer deserializes. The stale state is deleted. To keep open menus across a change, add fields with `#[serde(default)]` and avoid renaming or removing the ones in use.

An owner's tap whose data has the menu's prefix but doesn't decode as its action, such as an old button left after the action type changed, expires the menu too: it's answered "This menu has expired.", its buttons are removed and its state is deleted. It never reaches the routes. See [changing a type](buttons.md#changing-a-type) for the changes that keep old buttons decoding.

## Menus and conversations

A menu tap goes to its menu and leaves the person's [conversation](conversations.md) alone. It doesn't reach the conversation's step, doesn't interrupt it and doesn't restart its timeout, even for a conversation that sets `CAPTURES_EVERYTHING`. A menu never receives typed text.

A tap can start a conversation, for a button that asks for a value, and it can call `ctx.end_conversation()`. These are recorded and applied once the tap has succeeded, as anywhere else: `ctx.start` in a tap replaces the person's current conversation, whose `ended` runs with `Ended::Replaced` after the tap. An error in the tap discards them.

A conversation can't draw the menu that started it again. Instead, close or delete the menu when the conversation starts, and let the conversation open a fresh one when it ends. Say `Settings` also has a `name: String` field, and a `Rename` action whose `tap` hands the state to a conversation:

```rust
SettingsAction::Rename => {
    ctx.start(Rename { settings: std::mem::take(self) }).await?;

    return Ok(MenuFlow::Delete);
}
```

The conversation asks for the name, then opens the menu again with it:

```rust
#[derive(Default, Serialize, Deserialize)]
pub struct Rename {
    settings: Settings,
}

impl Conversation for Rename {
    const NAME: &'static str = "rename";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What should your profile be called?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let Some(text) = ctx.text() else {
            ctx.reply("Please answer with text.").await?;

            return Ok(Flow::Wait);
        };

        self.settings.name = text.to_owned();
        ctx.open(std::mem::take(&mut self.settings)).await?;

        Ok(Flow::End)
    }
}
```

Register the conversation as well, with `bot.conversation::<Rename>()`. `ctx.start` sends the question while the tap runs, the menu's message is deleted when the tap returns, and `Rename` becomes the person's conversation once the tap has succeeded.

## One tap at a time

Two taps on one menu never run at once. The second waits for the first, using a cache lock named like the menu's key with `:lock` added. As with [conversations](conversations.md#one-update-at-a-time), the lock is held for at most 30 seconds, and a tap that can't get it within 25 seconds is answered `503 Service Unavailable`. On a bot with conversations, a tap first takes the person's conversation lock, and the menu's lock inside it, so a tap and the person's conversation never race.

If the cache store fails while a tap takes a lock or loads the menu, the webhook also answers `503` and logs the error. Either way the tap isn't answered, and Telegram sends it again later.

## Storage and several servers

State lives in the app's cache, under the key `telegram:menu:{bot}:{chat_id}:{message_id}`. The value is the menu's `NAME`, the owner's user id, and its struct as JSON. Use a cache store every server can reach, such as `database` or `redis`, when the app runs on more than one server. Menus survive restarts and deploys whenever the cache does.

## Testing

Menus need no setup in tests. `tap(action)` presses the menu's button, and `menu::<M>()` reads its saved state:

```rust
use telegram_laravel::testing::prelude::*;

#[laravel::test]
async fn settings_switch_the_language(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await;
    app.telegram().tap(SettingsAction::Languages).await;
    telegram.assert_sent("editMessageText", |p| p["text"] == "Pick a language");

    app.telegram().tap(SettingsAction::Pick(Lang::De)).await;
    telegram.assert_sent("editMessageText", |p| p["text"].as_str().unwrap().starts_with("Language: Deutsch"));

    let settings = app.telegram().menu::<Settings>().await.expect("the menu is open");
    assert!(settings.lang == Lang::De);
}
```

`tap` lands on the latest message in the chat that has a button with exactly that data, so with two menus open it taps the one showing the button. `menu::<M>()` returns the state of the latest `M` menu in the builder's bot and chat that is still open, or `None` once it's closed, deleted or expired. Make the fields you read `pub`, or keep the test in the menu's module.

To test a deleted message or another Telegram error, make the fake fail the call:

```rust
telegram.fail("editMessageText", 400, "Bad Request: message to edit not found");
app.telegram().tap(SettingsAction::ToggleNotifications).await;

assert!(app.telegram().menu::<Settings>().await.is_none());
```

Travel past `TIMEOUT` with `app.travel(61.minutes())` to test expiry.

`render` is a plain function, so a unit test can check a screen without the fake. `view.text()` returns the text, and `view.rows()` the buttons row by row as (label, data) pairs, where data is the encoded callback data or the URL:

```rust
#[test]
fn the_current_language_is_marked() {
    let view = Settings { lang: Lang::De, screen: Screen::Languages, ..Default::default() }.render();

    assert_eq!(view.text(), "Pick a language");
    assert_eq!(view.rows().unwrap()[0], [("English", "settings:Pick:En"), ("✓ Deutsch", "settings:Pick:De")]);
}
```

`rows()` fails with the same reason a send would when a button's value can't be encoded. See [testing](testing.md#buttons-and-menus).

See also [buttons](buttons.md), [conversations](conversations.md) and [routing](routing.md).
